use super::cookies::is_https_request;
use axum::http::{header, HeaderMap, Uri};

pub(super) const fn is_state_changing_method(method: &axum::http::Method) -> bool {
    matches!(
        *method,
        axum::http::Method::POST
            | axum::http::Method::PUT
            | axum::http::Method::DELETE
            | axum::http::Method::PATCH
    )
}

fn normalize_host_for_scheme(host: &str, scheme: &str) -> String {
    let trimmed = host.trim();
    if scheme.eq_ignore_ascii_case("http") {
        trimmed
            .strip_suffix(":80")
            .unwrap_or(trimmed)
            .to_ascii_lowercase()
    } else if scheme.eq_ignore_ascii_case("https") {
        trimmed
            .strip_suffix(":443")
            .unwrap_or(trimmed)
            .to_ascii_lowercase()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

pub(super) fn url_matches_request_origin(
    raw_url: &str,
    request_host: &str,
    expected_scheme: Option<&str>,
) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url.trim()) else {
        return false;
    };
    let scheme = parsed.scheme();
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    if let Some(expected) = expected_scheme {
        if !scheme.eq_ignore_ascii_case(expected) {
            return false;
        }
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let origin_authority = parsed
        .port()
        .map_or_else(|| host.to_string(), |port| format!("{host}:{port}"));
    normalize_host_for_scheme(&origin_authority, scheme)
        == normalize_host_for_scheme(request_host, scheme)
}

pub(super) fn effective_request_host(headers: &HeaderMap) -> Option<&str> {
    if let Some(xfh) = headers
        .get("x-forwarded-host")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(xfh);
    }
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(super) fn validate_csrf_same_origin(headers: &HeaderMap, uri: &Uri) -> bool {
    let sec_fetch_site = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if let Some(site) = sec_fetch_site {
        if !site.eq_ignore_ascii_case("same-origin") && !site.eq_ignore_ascii_case("none") {
            return false;
        }
    }

    let expected_scheme = if sec_fetch_site.is_none() {
        Some(if is_https_request(headers, uri) {
            "https"
        } else {
            "http"
        })
    } else {
        None
    };

    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let Some(host) = effective_request_host(headers) else {
            return false;
        };
        return url_matches_request_origin(origin, host, expected_scheme);
    }

    if sec_fetch_site.is_some() {
        return true;
    }

    if let Some(referer) = headers.get(header::REFERER).and_then(|v| v.to_str().ok()) {
        let Some(host) = effective_request_host(headers) else {
            return false;
        };
        return url_matches_request_origin(referer, host, expected_scheme);
    }

    false
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use axum::http::{HeaderValue, Method};

    #[test]
    fn is_state_changing_method_classifies_http_verbs() {
        assert!(is_state_changing_method(&Method::POST));
        assert!(is_state_changing_method(&Method::PUT));
        assert!(is_state_changing_method(&Method::DELETE));
        assert!(is_state_changing_method(&Method::PATCH));

        assert!(!is_state_changing_method(&Method::GET));
        assert!(!is_state_changing_method(&Method::HEAD));
        assert!(!is_state_changing_method(&Method::OPTIONS));
    }

    #[test]
    fn url_matches_request_origin_handles_ports_schemes_and_ipv6() {
        assert!(url_matches_request_origin(
            "http://Example.COM:80/path",
            "example.com",
            Some("http")
        ));
        assert!(url_matches_request_origin(
            "https://example.com:443",
            "example.com:443",
            Some("HTTPS")
        ));
        assert!(!url_matches_request_origin(
            "http://example.com:8080",
            "example.com",
            Some("http")
        ));
        assert!(!url_matches_request_origin(
            "http://example.com",
            "example.com",
            Some("https")
        ));
        assert!(!url_matches_request_origin(
            "ftp://example.com",
            "example.com",
            None
        ));
        assert!(!url_matches_request_origin("null", "example.com", None));
        assert!(url_matches_request_origin(
            "http://[::1]:8686/login",
            "[::1]:8686",
            Some("http")
        ));
    }

    #[test]
    fn effective_request_host_prefers_first_non_empty_forwarded_host() {
        let mut headers = HeaderMap::new();
        assert_eq!(effective_request_host(&headers), None);

        headers.insert(header::HOST, HeaderValue::from_static("internal:8686"));
        assert_eq!(effective_request_host(&headers), Some("internal:8686"));

        headers.insert("x-forwarded-host", HeaderValue::from_static("  , ignored"));
        assert_eq!(effective_request_host(&headers), Some("internal:8686"));

        headers.insert(
            "x-forwarded-host",
            HeaderValue::from_static(" public.example.com , proxy.internal "),
        );
        assert_eq!(effective_request_host(&headers), Some("public.example.com"));
    }

    #[test]
    fn validate_csrf_same_origin_handles_sec_fetch_origin_and_referer_edges() {
        let uri: Uri = "/api/pools".parse().unwrap();

        // Cross-site Sec-Fetch-Site must be rejected even with matching Origin.
        let mut cross = HeaderMap::new();
        cross.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
        cross.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        cross.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://app.example.com"),
        );
        assert!(!validate_csrf_same_origin(&cross, &uri));

        // Sec-Fetch-Site: none without Origin/Referer is allowed (e.g. direct navigation).
        let mut direct = HeaderMap::new();
        direct.insert("sec-fetch-site", HeaderValue::from_static("none"));
        assert!(validate_csrf_same_origin(&direct, &uri));

        // Sec-Fetch-Site: same-origin with mismatched Origin must still be rejected.
        let mut mismatched = HeaderMap::new();
        mismatched.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        mismatched.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        mismatched.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example.com"),
        );
        assert!(!validate_csrf_same_origin(&mismatched, &uri));

        // Without Sec-Fetch-Site, Referer scheme must match effective HTTPS scheme.
        let mut referer_mismatch = HeaderMap::new();
        referer_mismatch.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        referer_mismatch.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        referer_mismatch.insert(
            header::REFERER,
            HeaderValue::from_static("http://app.example.com/settings"),
        );
        assert!(!validate_csrf_same_origin(&referer_mismatch, &uri));

        // Missing Origin, Referer, and Sec-Fetch-Site fails closed.
        let mut bare = HeaderMap::new();
        bare.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        assert!(!validate_csrf_same_origin(&bare, &uri));

        // Origin without Host fails closed.
        let mut no_host = HeaderMap::new();
        no_host.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://app.example.com"),
        );
        assert!(!validate_csrf_same_origin(&no_host, &uri));
    }
}
