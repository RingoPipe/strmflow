use super::sanitize::sanitize_request_path;
use axum::http::{Request, Response};
use std::time::Duration;
use tracing::Span;

#[derive(Clone, Debug)]
pub(super) struct RequestIdExt(pub(super) String);

#[derive(Clone, Copy, Debug)]
pub(super) struct HealthProbeResponse;

pub(super) fn make_span<B>(request: &Request<B>) -> Span {
    let method = request.method();
    let path = sanitize_request_path(request.uri());
    let request_id = request
        .extensions()
        .get::<RequestIdExt>()
        .map(|r| r.0.as_str())
        .unwrap_or("-");
    tracing::info_span!(
        "http_request",
        method = %method,
        path = %path,
        request_id = %request_id,
    )
}

pub(super) fn on_response(response: &Response<axum::body::Body>, latency: Duration, _span: &Span) {
    let status = response.status().as_u16();
    let latency_ms = latency.as_millis() as u64;
    let is_probe = response.extensions().get::<HealthProbeResponse>().is_some();
    if status >= 500 {
        tracing::error!(
            status = status,
            latency_ms = latency_ms,
            "http request completed"
        );
    } else if status >= 400 {
        tracing::warn!(
            status = status,
            latency_ms = latency_ms,
            "http request completed"
        );
    } else if is_probe {
        tracing::debug!(
            status = status,
            latency_ms = latency_ms,
            "http request completed"
        );
    } else {
        tracing::info!(
            status = status,
            latency_ms = latency_ms,
            "http request completed"
        );
    }
}
