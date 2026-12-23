use metrics::{describe_counter, describe_gauge, describe_histogram, Unit};

pub(super) fn register() {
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
