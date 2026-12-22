use metrics::{counter, gauge, histogram};
use std::time::Duration;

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
