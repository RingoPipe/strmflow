use metrics::{counter, gauge, histogram};
use std::time::Duration;

/// Normalizes an HTTP method string to a strictly bounded label set.
#[must_use]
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
#[must_use]
pub const fn http_status_class(status: u16) -> &'static str {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_http_method_enforces_bounded_canonical_set() {
        for canonical in ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] {
            assert_eq!(normalize_http_method(canonical), canonical);
        }

        for non_canonical in [
            "",
            "get",
            "Post",
            " GET ",
            "CONNECT",
            "TRACE",
            "PROPFIND",
            "MKCOL",
            "GET\nmethod=\"evil\"",
        ] {
            assert_eq!(
                normalize_http_method(non_canonical),
                "OTHER",
                "unexpected normalization for {non_canonical:?}"
            );
        }
    }

    #[test]
    fn http_status_class_maps_all_boundaries() {
        const CASES: &[(u16, &str)] = &[
            (0, "other"),
            (99, "other"),
            (100, "1xx"),
            (199, "1xx"),
            (200, "2xx"),
            (204, "2xx"),
            (299, "2xx"),
            (300, "3xx"),
            (304, "3xx"),
            (399, "3xx"),
            (400, "4xx"),
            (429, "4xx"),
            (499, "4xx"),
            (500, "5xx"),
            (503, "5xx"),
            (599, "5xx"),
            (600, "other"),
            (u16::MAX, "other"),
        ];

        for &(status, expected) in CASES {
            assert_eq!(
                http_status_class(status),
                expected,
                "status {status} should map to {expected}"
            );
        }
    }

    #[test]
    fn http_delivery_metrics_render_and_escape_prometheus_labels() {
        let handle = crate::metrics::install_prometheus_recorder().expect("install recorder");

        // Special characters in route labels must be escaped in Prometheus exposition format.
        let tricky_route = "/api/test/quote\"slash\\line\nend".to_string();
        record_http_request("GET", tricky_route, "2xx", Duration::from_millis(25));
        record_integration_request("emby_unit", "ok", Duration::from_millis(40));
        inc_sse_active_clients();
        dec_sse_active_clients();
        record_sse_dropped_events(0);
        record_sse_dropped_events(3);
        set_notify_queue_depth(7);
        record_notify_dropped("queue_full_unit");
        record_notify_delivery("webhook_unit", "delivered");

        let rendered = handle.render();
        assert!(
            rendered.contains(r#"route="/api/test/quote\"slash\\line\nend""#),
            "expected escaped route label in Prometheus output"
        );
        for expected in [
            "strmflow_http_requests_total{",
            "strmflow_http_request_duration_seconds_count{",
            "strmflow_integration_requests_total{target=\"emby_unit\",outcome=\"ok\"}",
            "strmflow_integration_request_duration_seconds_count{target=\"emby_unit\",outcome=\"ok\"}",
            "strmflow_sse_active_clients",
            "strmflow_sse_dropped_events_total",
            "strmflow_notify_queue_depth",
            "strmflow_notify_dropped_total{reason=\"queue_full_unit\"}",
            "strmflow_notify_delivery_total{job_kind=\"webhook_unit\",outcome=\"delivered\"}",
        ] {
            assert!(
                rendered.contains(expected),
                "expected {expected:?} in rendered Prometheus output"
            );
        }
    }

    #[test]
    fn http_delivery_metrics_record_extreme_durations_and_counts_without_panicking() {
        let _handle = crate::metrics::install_prometheus_recorder().expect("install recorder");
        record_http_request(
            normalize_http_method("PROPFIND"),
            "/api/boundary".to_string(),
            http_status_class(0),
            Duration::ZERO,
        );
        record_http_request(
            normalize_http_method("GET"),
            "/api/boundary".to_string(),
            http_status_class(u16::MAX),
            Duration::MAX,
        );
        record_integration_request("boundary_target", "timeout", Duration::ZERO);
        record_integration_request("boundary_target", "timeout", Duration::MAX);
        set_notify_queue_depth(0);
        set_notify_queue_depth(usize::MAX);
        record_sse_dropped_events(0);
        record_sse_dropped_events(1);
    }
}
