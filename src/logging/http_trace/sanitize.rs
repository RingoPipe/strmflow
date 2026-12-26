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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn test_resolve_request_id_handles_missing_valid_invalid_and_non_utf8_headers() {
        let empty = HeaderMap::new();
        assert!(uuid::Uuid::parse_str(&resolve_request_id(&empty)).is_ok());

        let mut valid = HeaderMap::new();
        valid.insert(
            REQUEST_ID_HEADER,
            HeaderValue::from_static("req-42:node_1.ok"),
        );
        assert_eq!(resolve_request_id(&valid), "req-42:node_1.ok");

        let mut non_utf8 = HeaderMap::new();
        non_utf8.insert(
            REQUEST_ID_HEADER,
            HeaderValue::from_bytes(b"\xff\xfe").unwrap(),
        );
        assert!(uuid::Uuid::parse_str(&resolve_request_id(&non_utf8)).is_ok());

        let mut too_long = HeaderMap::new();
        too_long.insert(
            REQUEST_ID_HEADER,
            HeaderValue::from_str(&"x".repeat(MAX_REQUEST_ID_LEN + 1)).unwrap(),
        );
        assert!(uuid::Uuid::parse_str(&resolve_request_id(&too_long)).is_ok());
    }

    #[test]
    fn test_is_health_probe_path_exact_matches_only() {
        for probe in ["/healthz", "/readyz", "/metrics"] {
            assert!(is_health_probe_path(probe));
        }
        for non_probe in [
            "/",
            "/healthz/",
            "/healthz/live",
            "/api/healthz",
            "/readyz2",
            "/metrics/prom",
        ] {
            assert!(!is_health_probe_path(non_probe), "path: {}", non_probe);
        }
    }
}
