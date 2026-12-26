use super::cookies::is_https_request;
use axum::http::{header, HeaderMap, Uri};

pub(super) const fn is_state_changing_method(method: &axum::http::Method) -> bool {
    !matches!(
        *method,
        axum::http::Method::GET
            | axum::http::Method::HEAD
            | axum::http::Method::OPTIONS
            | axum::http::Method::TRACE
    )
}

fn strip_default_port<'a>(host: &'a str, scheme: &str) -> &'a str {
    let trimmed = host.trim();
    if scheme.eq_ignore_ascii_case("http") {
        trimmed.strip_suffix(":80").unwrap_or(trimmed)
    } else if scheme.eq_ignore_ascii_case("https") {
        trimmed.strip_suffix(":443").unwrap_or(trimmed)
    } else {
        trimmed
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
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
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
    let normalized_request_host = strip_default_port(request_host, scheme);
    match parsed.port() {
        None => host.eq_ignore_ascii_case(normalized_request_host),
        Some(port) => {
            normalized_request_host
                .rsplit_once(':')
                .is_some_and(|(req_host, req_port)| {
                    !req_port.starts_with('0')
                        && req_port.parse::<u16>() == Ok(port)
                        && host.eq_ignore_ascii_case(req_host)
                })
        }
    }
}

fn single_utf8_header(
    headers: &HeaderMap,
    name: impl header::AsHeaderName,
) -> Result<Option<&str>, ()> {
    let mut values = headers.get_all(name).iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(());
    }
    first.to_str().map(Some).map_err(|_| ())
}

pub(super) fn effective_request_host(headers: &HeaderMap) -> Option<&str> {
    match single_utf8_header(headers, "x-forwarded-host") {
        Err(()) => return None,
        Ok(Some(raw_xfh)) => {
            if let Some(xfh) = raw_xfh
                .split(',')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(xfh);
            }
        }
        Ok(None) => {}
    }
    match single_utf8_header(headers, header::HOST) {
        Ok(Some(host)) => {
            let trimmed = host.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        }
        Ok(None) | Err(()) => None,
    }
}

pub(super) fn validate_csrf_same_origin(headers: &HeaderMap, uri: &Uri) -> bool {
    let mut has_sec_fetch_site = false;
    for raw in headers.get_all("sec-fetch-site") {
        let Ok(site) = raw.to_str().map(str::trim) else {
            return false;
        };
        if !site.eq_ignore_ascii_case("same-origin") && !site.eq_ignore_ascii_case("none") {
            return false;
        }
        has_sec_fetch_site = true;
    }

    let expected_scheme = if !has_sec_fetch_site {
        Some(if is_https_request(headers, uri) {
            "https"
        } else {
            "http"
        })
    } else {
        None
    };

    match single_utf8_header(headers, header::ORIGIN) {
        Err(()) => return false,
        Ok(Some(origin)) => {
            let Some(host) = effective_request_host(headers) else {
                return false;
            };
            return url_matches_request_origin(origin, host, expected_scheme);
        }
        Ok(None) => {}
    }

    match single_utf8_header(headers, header::REFERER) {
        Err(()) => return false,
        Ok(Some(referer)) => {
            let Some(host) = effective_request_host(headers) else {
                return false;
            };
            return url_matches_request_origin(referer, host, expected_scheme);
        }
        Ok(None) => {}
    }

    has_sec_fetch_site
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
        assert!(is_state_changing_method(
            &Method::from_bytes(b"MKCOL").unwrap()
        ));

        assert!(!is_state_changing_method(&Method::GET));
        assert!(!is_state_changing_method(&Method::HEAD));
        assert!(!is_state_changing_method(&Method::OPTIONS));
        assert!(!is_state_changing_method(&Method::TRACE));
    }

    #[test]
    fn url_matches_request_origin_handles_ports_schemes_userinfo_and_ipv6() {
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
            "http://example.com:8080",
            "example.com:08080",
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
        assert!(!url_matches_request_origin(
            "https://attacker@example.com",
            "example.com",
            Some("https")
        ));
        assert!(!url_matches_request_origin(
            "https://user:pass@example.com",
            "example.com",
            Some("https")
        ));
        assert!(url_matches_request_origin(
            "http://[::1]:8686/login",
            "[::1]:8686",
            Some("http")
        ));
        assert!(url_matches_request_origin(
            "http://[2001:db8::1]:80/login",
            "[2001:DB8::1]",
            Some("http")
        ));
    }

    #[test]
    fn effective_request_host_prefers_first_non_empty_forwarded_host_and_rejects_duplicates() {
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

        // Duplicate X-Forwarded-Host fails closed.
        headers.append("x-forwarded-host", HeaderValue::from_static("evil.example"));
        assert_eq!(effective_request_host(&headers), None);

        // Duplicate Host headers fail closed.
        let mut dup_host = HeaderMap::new();
        dup_host.append(header::HOST, HeaderValue::from_static("a.example"));
        dup_host.append(header::HOST, HeaderValue::from_static("b.example"));
        assert_eq!(effective_request_host(&dup_host), None);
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

    #[test]
    fn validate_csrf_same_origin_fails_closed_on_malformed_and_duplicate_headers() {
        let uri: Uri = "/api/pools".parse().unwrap();

        // Duplicate Sec-Fetch-Site containing cross-site must fail closed.
        let mut dup_sfs = HeaderMap::new();
        dup_sfs.append("sec-fetch-site", HeaderValue::from_static("same-origin"));
        dup_sfs.append("sec-fetch-site", HeaderValue::from_static("cross-site"));
        assert!(!validate_csrf_same_origin(&dup_sfs, &uri));

        // Non-UTF-8 Origin must fail closed even when Sec-Fetch-Site is same-origin.
        let mut bad_origin = HeaderMap::new();
        bad_origin.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        bad_origin.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        bad_origin.insert(
            header::ORIGIN,
            HeaderValue::from_bytes(b"https://\xff.example.com").unwrap(),
        );
        assert!(!validate_csrf_same_origin(&bad_origin, &uri));

        // Duplicate Origin headers must fail closed.
        let mut dup_origin = HeaderMap::new();
        dup_origin.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        dup_origin.append(
            header::ORIGIN,
            HeaderValue::from_static("http://app.example.com"),
        );
        dup_origin.append(
            header::ORIGIN,
            HeaderValue::from_static("http://evil.example.com"),
        );
        assert!(!validate_csrf_same_origin(&dup_origin, &uri));

        // Cross-origin Referer with Sec-Fetch-Site: same-origin must fail closed.
        let mut cross_referer = HeaderMap::new();
        cross_referer.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        cross_referer.insert(header::HOST, HeaderValue::from_static("app.example.com"));
        cross_referer.insert(
            header::REFERER,
            HeaderValue::from_static("https://evil.example.com/attack"),
        );
        assert!(!validate_csrf_same_origin(&cross_referer, &uri));
    }
}
