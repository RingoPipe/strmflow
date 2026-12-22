use super::cookies::is_https_request;
use axum::http::{header, HeaderMap, Uri};

pub(super) fn is_state_changing_method(method: &axum::http::Method) -> bool {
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
    let origin_authority = match parsed.port() {
        Some(port) => format!("{}:{}", host, port),
        None => host.to_string(),
    };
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
