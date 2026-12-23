use axum::http::{header::HeaderName, HeaderMap, Uri};

pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");
const MAX_REQUEST_ID_LEN: usize = 128;

/// Returns only the path component of an HTTP URI, stripping any query string so sensitive
/// tokens (`code`, `token`, `api_key`, etc.) are never recorded in trace spans.
pub fn sanitize_request_path(uri: &Uri) -> &str {
    uri.path()
}

/// Validates an inbound `X-Request-Id` header value to prevent log and header injection.
pub fn sanitize_request_id(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_REQUEST_ID_LEN {
        return None;
    }
    if raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        Some(raw.to_string())
    } else {
        None
    }
}

pub(super) fn resolve_request_id(headers: &HeaderMap) -> String {
    headers
        .get(&REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(sanitize_request_id)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
}

pub(super) fn is_health_probe_path(path: &str) -> bool {
    matches!(path, "/healthz" | "/readyz" | "/metrics")
}
