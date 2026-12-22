use metrics::{counter, describe_counter, describe_gauge, describe_histogram, Unit};

pub(super) fn register_metric_descriptions() {
    register_http_and_gdrive_metric_descriptions();
    register_sync_and_runtime_metric_descriptions();
    register_storage_and_delivery_metric_descriptions();
    register_updater_and_archive_metric_descriptions();
}

fn register_http_and_gdrive_metric_descriptions() {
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
}

fn register_sync_and_runtime_metric_descriptions() {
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
}

fn register_storage_and_delivery_metric_descriptions() {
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
