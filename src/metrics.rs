use crate::gdrive::PoolErrorKind;
use crate::updater::UpdateCapability;
use anyhow::{anyhow, Result};
use metrics::{
    counter, describe_counter, describe_gauge, describe_histogram, gauge, histogram, Unit,
};
use metrics_exporter_prometheus::{Matcher, PrometheusBuilder, PrometheusHandle};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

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

fn register_metric_descriptions() {
    // HTTP server metrics
    describe_counter!(
        "strmflow_http_requests_total",
        Unit::Count,
        "Total HTTP requests served by StrmFlow grouped by method, matched route, and status class"
    );
    describe_histogram!(
        "strmflow_http_request_duration_seconds",
        Unit::Seconds,
        "HTTP request latency in seconds grouped by method, matched route, and status class"
    );

    // Google Drive API metrics
    describe_counter!(
        "strmflow_gdrive_api_calls_total",
        Unit::Count,
        "Total Google Drive account calls grouped by outcome"
    );
    describe_histogram!(
        "strmflow_gdrive_api_call_duration_seconds",
        Unit::Seconds,
        "Google Drive account call duration in seconds grouped by outcome"
    );
    describe_histogram!(
        "strmflow_gdrive_rate_slot_wait_seconds",
        Unit::Seconds,
        "Time spent waiting for a per-account Google Drive QPS rate slot in seconds"
    );
    describe_counter!(
        "strmflow_gdrive_retries_total",
        Unit::Count,
        "Total Google Drive API retry attempts grouped by HTTP method and retry reason"
    );
    describe_counter!(
        "strmflow_gdrive_pool_errors_total",
        Unit::Count,
        "Total Google Drive account pool errors grouped by PoolErrorKind"
    );
    describe_counter!(
        "strmflow_gdrive_download_size_limit_rejections_total",
        Unit::Count,
        "Total in-memory Google Drive downloads rejected for exceeding the size ceiling grouped by stage"
    );

    // Sync & workflow metrics
    describe_counter!(
        "strmflow_sync_runs_total",
        Unit::Count,
        "Total completed sync executions grouped by mode and outcome"
    );
    describe_histogram!(
        "strmflow_sync_duration_seconds",
        Unit::Seconds,
        "Sync execution duration in seconds grouped by mode"
    );
    describe_counter!(
        "strmflow_sync_incremental_overflow_total",
        Unit::Count,
        "Total incremental sync backlog overflows that triggered full tree rebuild fallback"
    );
    describe_counter!(
        "strmflow_workflow_runs_total",
        Unit::Count,
        "Total completed workflow executions grouped by status"
    );
    describe_histogram!(
        "strmflow_workflow_duration_seconds",
        Unit::Seconds,
        "Workflow execution duration in seconds grouped by status"
    );

    // Background reliability metrics
    describe_counter!(
        "strmflow_background_task_panics_total",
        Unit::Count,
        "Total background task panics reaped from JoinSet pools grouped by pool"
    );
    describe_counter!(
        "strmflow_background_errors_total",
        Unit::Count,
        "Total background scheduler, webhook, and renewal errors grouped by component and kind"
    );
    describe_counter!(
        "strmflow_watch_renewals_total",
        Unit::Count,
        "Total Google Drive watch channel renewal attempts grouped by outcome"
    );

    // Live gauges
    describe_gauge!(
        "strmflow_active_jobs",
        Unit::Count,
        "Currently running background jobs grouped by job kind"
    );
    describe_gauge!(
        "strmflow_pending_approval_batches",
        Unit::Count,
        "Number of pending deletion approval batches awaiting operator action"
    );
    describe_gauge!(
        "strmflow_pending_oversized_meta_batches",
        Unit::Count,
        "Number of pending oversized metadata approval batches awaiting operator action"
    );

    // SQLite & process metrics
    describe_histogram!(
        "strmflow_sqlite_reader_wait_seconds",
        Unit::Seconds,
        "Time spent waiting to acquire a read-only SQLite connection from ReaderPool"
    );
    describe_gauge!(
        "strmflow_sqlite_active_readers",
        Unit::Count,
        "Number of currently checked-out SQLite reader connections"
    );
    describe_histogram!(
        "strmflow_sqlite_writer_wait_seconds",
        Unit::Seconds,
        "Time spent waiting to acquire the SQLite writer Mutex"
    );
    describe_gauge!(
        "strmflow_sqlite_wal_size_bytes",
        Unit::Bytes,
        "Current size of the SQLite write-ahead log (WAL) file in bytes"
    );
    describe_counter!(
        "strmflow_db_json_deserialize_errors_total",
        Unit::Count,
        "Total JSON deserialization errors encountered when reading JSON-backed SQLite tables grouped by table"
    );
    describe_gauge!(
        "strmflow_process_uptime_seconds",
        Unit::Seconds,
        "Elapsed uptime of the StrmFlow server process in seconds"
    );
    // Async disk log writer metrics
    describe_counter!(
        "strmflow_log_dropped_events_total",
        Unit::Count,
        "Total log events dropped because the async disk log writer channel was full"
    );
    describe_counter!(
        "strmflow_log_write_errors_total",
        Unit::Count,
        "Total disk log I/O errors encountered by the async log writer"
    );
    counter!("strmflow_log_dropped_events_total").increment(0);
    counter!("strmflow_log_write_errors_total").increment(0);

    // Downstream integration metrics
    describe_counter!(
        "strmflow_integration_requests_total",
        Unit::Count,
        "Total outbound integration HTTP requests grouped by target and outcome"
    );
    describe_histogram!(
        "strmflow_integration_request_duration_seconds",
        Unit::Seconds,
        "Outbound integration HTTP request duration in seconds grouped by target and outcome"
    );

    // Deletion circuit breaker metrics
    describe_counter!(
        "strmflow_circuit_breaker_triggers_total",
        Unit::Count,
        "Total deletion circuit breaker trips grouped by sync mode and trigger reason"
    );

    // Oversized metadata guard metrics
    describe_counter!(
        "strmflow_oversized_meta_skipped_total",
        Unit::Count,
        "Total oversized metadata files skipped by the metadata size guard grouped by sync mode and source"
    );
    describe_counter!(
        "strmflow_oversized_meta_actions_total",
        Unit::Count,
        "Total oversized metadata approval lifecycle actions grouped by action"
    );

    // SSE log stream metrics
    describe_gauge!(
        "strmflow_sse_active_clients",
        Unit::Count,
        "Number of currently connected SSE log stream clients"
    );
    describe_counter!(
        "strmflow_sse_dropped_events_total",
        Unit::Count,
        "Total SSE log events dropped due to broadcast channel lag"
    );

    // Notification dispatch queue metrics
    describe_gauge!(
        "strmflow_notify_queue_depth",
        Unit::Count,
        "Current number of queued notifications waiting in the async notification dispatch queue"
    );
    describe_counter!(
        "strmflow_notify_dropped_total",
        Unit::Count,
        "Total notifications dropped before delivery grouped by drop reason"
    );
    describe_counter!(
        "strmflow_notify_delivery_total",
        Unit::Count,
        "Total queued notification jobs processed by the notification worker grouped by job kind and outcome"
    );

    register_updater_and_archive_metric_descriptions();
}

fn register_updater_and_archive_metric_descriptions() {
    // Self-updater metrics
    describe_counter!(
        "strmflow_updater_checks_total",
        Unit::Count,
        "Total self-updater version checks grouped by channel and outcome"
    );
    describe_histogram!(
        "strmflow_updater_check_duration_seconds",
        Unit::Seconds,
        "Self-updater version check duration in seconds grouped by channel and outcome"
    );
    describe_counter!(
        "strmflow_updater_applies_total",
        Unit::Count,
        "Total self-updater apply attempts grouped by capability and outcome"
    );
    describe_histogram!(
        "strmflow_updater_apply_duration_seconds",
        Unit::Seconds,
        "Self-updater apply duration in seconds grouped by capability and outcome"
    );
    describe_counter!(
        "strmflow_updater_restart_lease_expirations_total",
        Unit::Count,
        "Total self-updater restart leases that expired without process exit"
    );
    counter!("strmflow_updater_restart_lease_expirations_total").increment(0);

    // Archive download streaming metrics
    describe_gauge!(
        "strmflow_archive_downloads_active",
        Unit::Count,
        "Currently streaming file manager archive downloads grouped by format"
    );
    describe_counter!(
        "strmflow_archive_downloads_total",
        Unit::Count,
        "Total finished file manager archive downloads grouped by format, mode, and outcome"
    );
    describe_counter!(
        "strmflow_archive_download_bytes_total",
        Unit::Bytes,
        "Total archive bytes streamed by file manager archive producers grouped by format"
    );
    describe_histogram!(
        "strmflow_archive_download_duration_seconds",
        Unit::Seconds,
        "File manager archive download streaming duration in seconds grouped by format, mode, and outcome"
    );
}

/// Normalizes an HTTP method string to a strictly bounded label set.
pub fn normalize_http_method(method: &str) -> &'static str {
    match method {
        "GET" => "GET",
        "POST" => "POST",
        "PUT" => "PUT",
        "PATCH" => "PATCH",
        "DELETE" => "DELETE",
        "HEAD" => "HEAD",
        "OPTIONS" => "OPTIONS",
        _ => "OTHER",
    }
}

/// Maps an HTTP status code to a bounded status class label (`1xx`..`5xx`).
pub fn http_status_class(status: u16) -> &'static str {
    match status {
        100..=199 => "1xx",
        200..=299 => "2xx",
        300..=399 => "3xx",
        400..=499 => "4xx",
        500..=599 => "5xx",
        _ => "other",
    }
}

pub fn record_http_request(
    method: &'static str,
    route: String,
    status_class: &'static str,
    duration: Duration,
) {
    counter!(
        "strmflow_http_requests_total",
        "method" => method,
        "route" => route.clone(),
        "status_class" => status_class
    )
    .increment(1);
    histogram!(
        "strmflow_http_request_duration_seconds",
        "method" => method,
        "route" => route,
        "status_class" => status_class
    )
    .record(duration.as_secs_f64());
}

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

pub fn pool_error_kind_label(kind: PoolErrorKind) -> &'static str {
    match kind {
        PoolErrorKind::RateLimited => "rate_limited",
        PoolErrorKind::DailyQuota => "daily_quota",
        PoolErrorKind::DownloadQuota => "download_quota",
        PoolErrorKind::AuthDead => "auth_dead",
        PoolErrorKind::DriveDenied => "drive_denied",
        PoolErrorKind::WriteDenied => "write_denied",
        PoolErrorKind::NotFound => "not_found",
        PoolErrorKind::Transient => "transient",
        PoolErrorKind::Fatal => "fatal",
    }
}

pub fn record_gdrive_pool_error(kind: PoolErrorKind) {
    counter!(
        "strmflow_gdrive_pool_errors_total",
        "kind" => pool_error_kind_label(kind)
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

pub fn record_gdrive_download_size_limit_rejection(stage: &'static str) {
    counter!(
        "strmflow_gdrive_download_size_limit_rejections_total",
        "stage" => stage
    )
    .increment(1);
}

pub fn record_sqlite_reader_wait(wait: Duration) {
    histogram!("strmflow_sqlite_reader_wait_seconds").record(wait.as_secs_f64());
}

pub fn inc_sqlite_active_readers() {
    gauge!("strmflow_sqlite_active_readers").increment(1.0);
}

pub fn dec_sqlite_active_readers() {
    gauge!("strmflow_sqlite_active_readers").decrement(1.0);
}

pub fn record_sqlite_writer_wait(wait: Duration) {
    histogram!("strmflow_sqlite_writer_wait_seconds").record(wait.as_secs_f64());
}

/// Increments the bounded counter for JSON deserialization failures on JSON-backed SQLite tables.
pub fn record_db_json_deserialize_error(table: &str) {
    let table_label: &'static str = match table {
        "sync_tasks" => "sync_tasks",
        "pending_approvals" => "pending_approvals",
        "sync_history" => "sync_history",
        "gd_accounts" => "gd_accounts",
        "gd_account_pools" => "gd_account_pools",
        "workflows" => "workflows",
        "workflow_runs" => "workflow_runs",
        _ => "other",
    };
    counter!(
        "strmflow_db_json_deserialize_errors_total",
        "table" => table_label
    )
    .increment(1);
}

/// Refreshes lightweight scrape-time gauges without acquiring any SQLite locks.
pub fn refresh_scrape_gauges(started_at: Instant, wal_size_bytes: u64) {
    gauge!("strmflow_process_uptime_seconds").set(started_at.elapsed().as_secs_f64());
    gauge!("strmflow_sqlite_wal_size_bytes").set(wal_size_bytes as f64);
}

pub fn record_background_task_panic(pool: &'static str) {
    counter!("strmflow_background_task_panics_total", "pool" => pool).increment(1);
}

pub fn record_background_error(component: &'static str, kind: &'static str) {
    counter!(
        "strmflow_background_errors_total",
        "component" => component,
        "kind" => kind
    )
    .increment(1);
}

pub fn record_watch_renewal(outcome: &'static str) {
    counter!("strmflow_watch_renewals_total", "outcome" => outcome).increment(1);
}

fn panic_payload_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

/// Inspects a `JoinError` from a `JoinSet` or `JoinHandle`, logging and counting panics while
/// ignoring cooperative aborts/cancellations. Returns `true` if a panic was recorded.
pub fn record_join_error(
    pool: &'static str,
    join_err: tokio::task::JoinError,
    coord: Option<&crate::engine::SyncCoordinator>,
) -> bool {
    if !join_err.is_panic() {
        return false;
    }
    let msg = panic_payload_message(join_err.into_panic());
    tracing::error!(
        pool = pool,
        panic = %msg,
        "Background task panicked in '{}' pool: {}",
        pool,
        msg
    );
    record_background_task_panic(pool);
    if let Some(coord) = coord {
        coord.emit_log(
            "ERROR",
            "BackgroundTask",
            format!("后台任务池 '{}' 发生 panic: {}", pool, msg),
        );
    }
    true
}

/// Inspects a completed `JoinSet` task result, logging and counting panics while ignoring
/// cooperative aborts/cancellations. Returns `true` if a panic was recorded.
pub fn record_join_result(
    pool: &'static str,
    res: std::result::Result<(), tokio::task::JoinError>,
    coord: Option<&crate::engine::SyncCoordinator>,
) -> bool {
    match res {
        Ok(()) => false,
        Err(join_err) => record_join_error(pool, join_err, coord),
    }
}

/// Reaps all already-finished tasks from a `JoinSet`, logging and counting any task panics.
/// Returns the number of panics observed.
pub fn reap_join_set_finished(
    tasks: &mut tokio::task::JoinSet<()>,
    pool: &'static str,
    coord: Option<&crate::engine::SyncCoordinator>,
) -> usize {
    let mut panics = 0usize;
    while let Some(res) = tasks.try_join_next() {
        if record_join_result(pool, res, coord) {
            panics += 1;
        }
    }
    panics
}

/// Drains a `JoinSet` within `timeout`, aborting remaining tasks on timeout and reaping any
/// task panics observed during draining or post-abort cleanup.
pub async fn drain_join_set(
    tasks: &mut tokio::task::JoinSet<()>,
    timeout: Duration,
    pool: &'static str,
    coord: Option<&crate::engine::SyncCoordinator>,
) -> bool {
    if tasks.is_empty() {
        return true;
    }
    let drained = tokio::time::timeout(timeout, async {
        while let Some(res) = tasks.join_next().await {
            record_join_result(pool, res, coord);
        }
    })
    .await
    .is_ok();
    if !drained {
        let remaining = tasks.len();
        tracing::warn!(
            "Timed out waiting for {} {} task(s) to exit; aborting remaining tasks",
            remaining,
            pool
        );
        tasks.abort_all();
        while let Some(res) = tasks.join_next().await {
            record_join_result(pool, res, coord);
        }
    }
    drained
}

/// Increments the monotonic counter for dropped async disk log events.
pub fn record_log_dropped_event() {
    counter!("strmflow_log_dropped_events_total").increment(1);
}

/// Increments the monotonic counter for async disk log I/O errors.
pub fn record_log_write_error() {
    counter!("strmflow_log_write_errors_total").increment(1);
}

pub fn record_integration_request(target: &'static str, outcome: &'static str, duration: Duration) {
    counter!(
        "strmflow_integration_requests_total",
        "target" => target,
        "outcome" => outcome
    )
    .increment(1);
    histogram!(
        "strmflow_integration_request_duration_seconds",
        "target" => target,
        "outcome" => outcome
    )
    .record(duration.as_secs_f64());
}

pub fn record_circuit_breaker_trigger(mode: &'static str, reason: &'static str) {
    counter!(
        "strmflow_circuit_breaker_triggers_total",
        "mode" => mode,
        "reason" => reason
    )
    .increment(1);
}

pub fn inc_sse_active_clients() {
    gauge!("strmflow_sse_active_clients").increment(1.0);
}

pub fn dec_sse_active_clients() {
    gauge!("strmflow_sse_active_clients").decrement(1.0);
}

pub fn record_sse_dropped_events(skipped: u64) {
    if skipped > 0 {
        counter!("strmflow_sse_dropped_events_total").increment(skipped);
    }
}

pub fn set_notify_queue_depth(depth: usize) {
    gauge!("strmflow_notify_queue_depth").set(depth as f64);
}

pub fn record_notify_dropped(reason: &'static str) {
    counter!("strmflow_notify_dropped_total", "reason" => reason).increment(1);
}

pub fn record_notify_delivery(job_kind: &'static str, outcome: &'static str) {
    counter!(
        "strmflow_notify_delivery_total",
        "job_kind" => job_kind,
        "outcome" => outcome
    )
    .increment(1);
}

/// Normalizes an updater channel string to a strictly bounded label set (`stable` or `dev`).
pub fn updater_channel_label(channel: &str) -> &'static str {
    if channel.trim().eq_ignore_ascii_case("dev") {
        "dev"
    } else {
        "stable"
    }
}

/// Maps `UpdateCapability` to a strictly bounded Prometheus label.
pub fn updater_capability_label(capability: UpdateCapability) -> &'static str {
    match capability {
        UpdateCapability::DockerSocket => "docker_socket",
        UpdateCapability::WatchtowerApi => "watchtower_api",
        UpdateCapability::DockerManual => "docker_manual",
        UpdateCapability::NativeBinary => "native_binary",
    }
}

pub fn record_updater_check(channel: &str, outcome: &'static str, duration: Duration) {
    let channel_label = updater_channel_label(channel);
    counter!(
        "strmflow_updater_checks_total",
        "channel" => channel_label,
        "outcome" => outcome
    )
    .increment(1);
    histogram!(
        "strmflow_updater_check_duration_seconds",
        "channel" => channel_label,
        "outcome" => outcome
    )
    .record(duration.as_secs_f64());
}

pub fn record_updater_apply(
    capability: UpdateCapability,
    outcome: &'static str,
    duration: Duration,
) {
    let capability_label = updater_capability_label(capability);
    counter!(
        "strmflow_updater_applies_total",
        "capability" => capability_label,
        "outcome" => outcome
    )
    .increment(1);
    histogram!(
        "strmflow_updater_apply_duration_seconds",
        "capability" => capability_label,
        "outcome" => outcome
    )
    .record(duration.as_secs_f64());
}

pub fn record_updater_restart_lease_expiration() {
    counter!("strmflow_updater_restart_lease_expirations_total").increment(1);
}

pub fn inc_archive_downloads_active(format: &'static str) {
    gauge!("strmflow_archive_downloads_active", "format" => format).increment(1.0);
}

pub fn dec_archive_downloads_active(format: &'static str) {
    gauge!("strmflow_archive_downloads_active", "format" => format).decrement(1.0);
}

pub fn record_archive_download_bytes(format: &'static str, bytes: u64) {
    if bytes > 0 {
        counter!("strmflow_archive_download_bytes_total", "format" => format).increment(bytes);
    }
}

pub fn record_archive_download_finished(
    format: &'static str,
    mode: &'static str,
    outcome: &'static str,
    duration: Duration,
) {
    counter!(
        "strmflow_archive_downloads_total",
        "format" => format,
        "mode" => mode,
        "outcome" => outcome
    )
    .increment(1);
    histogram!(
        "strmflow_archive_download_duration_seconds",
        "format" => format,
        "mode" => mode,
        "outcome" => outcome
    )
    .record(duration.as_secs_f64());
}

/// Shared byte counter for streaming archive producers so chunk senders can update
/// `strmflow_archive_download_bytes_total` live while keeping an exact total for logging.
#[derive(Debug, Clone)]
pub struct ArchiveByteTracker {
    format: &'static str,
    bytes_sent: Arc<AtomicU64>,
}

impl ArchiveByteTracker {
    pub fn add(&self, bytes: u64) {
        if bytes > 0 {
            self.bytes_sent.fetch_add(bytes, Ordering::Relaxed);
            record_archive_download_bytes(self.format, bytes);
        }
    }

    pub fn total_bytes(&self) -> u64 {
        self.bytes_sent.load(Ordering::Relaxed)
    }
}

/// RAII guard for spawned archive producer tasks that keeps `strmflow_archive_downloads_active`
/// balanced even if the task is aborted or panics before calling `finish`.
pub struct ArchiveDownloadGuard {
    format: &'static str,
    mode: &'static str,
    started_at: Instant,
    byte_tracker: ArchiveByteTracker,
    finished: bool,
}

impl ArchiveDownloadGuard {
    pub fn new(format: &'static str, mode: &'static str) -> Self {
        inc_archive_downloads_active(format);
        Self {
            format,
            mode,
            started_at: Instant::now(),
            byte_tracker: ArchiveByteTracker {
                format,
                bytes_sent: Arc::new(AtomicU64::new(0)),
            },
            finished: false,
        }
    }

    pub fn byte_tracker(&self) -> ArchiveByteTracker {
        self.byte_tracker.clone()
    }

    pub fn finish(mut self, outcome: &'static str) -> (u64, Duration) {
        self.finished = true;
        let elapsed = self.started_at.elapsed();
        let bytes_sent = self.byte_tracker.total_bytes();
        record_archive_download_finished(self.format, self.mode, outcome, elapsed);
        (bytes_sent, elapsed)
    }
}

impl Drop for ArchiveDownloadGuard {
    fn drop(&mut self) {
        dec_archive_downloads_active(self.format);
        if !self.finished {
            record_archive_download_finished(
                self.format,
                self.mode,
                "error",
                self.started_at.elapsed(),
            );
        }
    }
}
