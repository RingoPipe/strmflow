use metrics::{describe_counter, describe_gauge, describe_histogram, Unit};

pub(super) fn register() {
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
