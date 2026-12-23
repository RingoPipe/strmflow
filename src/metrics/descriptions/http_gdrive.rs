use metrics::{describe_counter, describe_histogram, Unit};

pub(super) fn register() {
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
