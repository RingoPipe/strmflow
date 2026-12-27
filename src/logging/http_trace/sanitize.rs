use super::super::redact::{redact_log_text, strip_control_chars, truncate_utf8_with_suffix};
use axum::http::{header::HeaderName, HeaderMap, Uri};
use std::borrow::Cow;

pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");
const MAX_REQUEST_ID_LEN: usize = 128;
const MAX_LOGGED_REQUEST_PATH_LEN: usize = 512;

/// Returns only the path component of an HTTP URI, stripping any query string so sensitive
/// tokens (`code`, `token`, `api_key`, etc.) are never recorded in trace spans.
pub fn sanitize_request_path(uri: &Uri) -> &str {
    uri.path()
}

/// Sanitizes an HTTP URI path for trace spans by redacting embedded secrets (e.g. matrix
/// parameters or path tokens), replacing control characters, and bounding length.
pub(super) fn sanitize_request_path_for_log(uri: &Uri) -> Cow<'_, str> {
    let path = sanitize_request_path(uri);
    let redacted = redact_log_text(path);
    let clean = match redacted {
        Cow::Borrowed(s) => strip_control_chars(s),
        Cow::Owned(s) => match strip_control_chars(&s) {
            Cow::Borrowed(_) => Cow::Owned(s),
            Cow::Owned(cleaned) => Cow::Owned(cleaned),
        },
    };
    truncate_utf8_with_suffix(clean, MAX_LOGGED_REQUEST_PATH_LEN, "...")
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
    let mut values = headers.get_all(&REQUEST_ID_HEADER).iter();
    match (values.next(), values.next()) {
        (Some(first), None) => first
            .to_str()
            .ok()
            .and_then(sanitize_request_id)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        _ => uuid::Uuid::new_v4().to_string(),
    }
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

    #[test]
    fn test_resolve_request_id_rejects_duplicate_headers_and_path_redacts_matrix_secrets() {
        let mut dup = HeaderMap::new();
        dup.append(REQUEST_ID_HEADER, HeaderValue::from_static("req-first"));
        dup.append(REQUEST_ID_HEADER, HeaderValue::from_static("req-second"));
        let resolved = resolve_request_id(&dup);
        assert_ne!(resolved, "req-first");
        assert_ne!(resolved, "req-second");
        assert!(uuid::Uuid::parse_str(&resolved).is_ok());

        let matrix_uri: Uri = "/api/v1/items;jsessionid=super_secret_sid;token=tok_abc?code=q_code"
            .parse()
            .unwrap();
        let logged = sanitize_request_path_for_log(&matrix_uri);
        assert!(!logged.contains("super_secret_sid"), "got: {logged}");
        assert!(!logged.contains("tok_abc"), "got: {logged}");
        assert!(!logged.contains("q_code"), "got: {logged}");
        assert!(logged.starts_with("/api/v1/items"));

        let long_uri: Uri = format!("/api/{}", "a".repeat(MAX_LOGGED_REQUEST_PATH_LEN + 100))
            .parse()
            .unwrap();
        let bounded = sanitize_request_path_for_log(&long_uri);
        assert!(bounded.len() <= MAX_LOGGED_REQUEST_PATH_LEN);
        assert!(bounded.ends_with("..."));
    }
}
