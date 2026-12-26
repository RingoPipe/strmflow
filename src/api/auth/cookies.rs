use super::super::ApiState;
use crate::models::{constant_time_eq, AuthConfig};
use axum::http::{header, HeaderMap, Uri};
use chrono::Utc;

pub(super) const SESSION_COOKIE_NAME: &str = "strmflow_session";
pub(super) const SESSION_TTL_SECS: i64 = 7 * 24 * 60 * 60;
pub(super) const MAX_ACTIVE_SESSIONS: usize = 128;

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub auth_fingerprint: [u8; 32],
    pub created_at: chrono::DateTime<Utc>,
    pub expires_at: chrono::DateTime<Utc>,
}

impl AuthSession {
    pub(super) fn is_expired(&self, now: chrono::DateTime<Utc>) -> bool {
        now >= self.expires_at
    }
}

pub(super) fn generate_session_token() -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use rand::{rngs::OsRng, RngCore};

    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(in crate::api) fn auth_credentials_fingerprint(auth: &AuthConfig) -> [u8; 32] {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for field in [&auth.username, &auth.password, &auth.api_token] {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field.as_bytes());
    }
    hasher.finalize().into()
}

pub(super) fn is_https_request(headers: &HeaderMap, uri: &Uri) -> bool {
    if uri
        .scheme_str()
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https"))
    {
        return true;
    }
    if let Some(proto) = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
    {
        if proto
            .split(',')
            .next()
            .is_some_and(|first| first.trim().eq_ignore_ascii_case("https"))
        {
            return true;
        }
    }
    if let Some(forwarded) = headers.get(header::FORWARDED).and_then(|v| v.to_str().ok()) {
        if let Some(outermost_hop) = forwarded.split(',').next() {
            for part in outermost_hop.split(';') {
                if let Some((k, v)) = part.trim().split_once('=') {
                    if k.trim().eq_ignore_ascii_case("proto")
                        && v.trim().trim_matches('"').eq_ignore_ascii_case("https")
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub(super) fn build_session_cookie(
    value: &str,
    max_age_secs: i64,
    secure: bool,
) -> header::HeaderValue {
    let clamped_max_age = max_age_secs.max(0);
    let mut cookie = format!(
        "{SESSION_COOKIE_NAME}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={clamped_max_age}"
    );
    if secure {
        cookie.push_str("; Secure");
    }
    header::HeaderValue::from_str(&cookie).unwrap_or_else(|_| {
        if secure {
            header::HeaderValue::from_static(
                "strmflow_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0; Secure",
            )
        } else {
            header::HeaderValue::from_static(
                "strmflow_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0",
            )
        }
    })
}

pub(super) fn extract_session_cookie(headers: &HeaderMap) -> Option<&str> {
    let mut matched: Option<&str> = None;
    for raw in headers.get_all(header::COOKIE) {
        let Ok(cookie_str) = raw.to_str() else {
            continue;
        };
        for pair in cookie_str.split(';') {
            let Some((name, val)) = pair.trim().split_once('=') else {
                continue;
            };
            if name.trim() == SESSION_COOKIE_NAME {
                let token = val.trim();
                if token.is_empty() {
                    continue;
                }
                match matched {
                    None => matched = Some(token),
                    Some(prev) if prev == token => {}
                    Some(_) => return None,
                }
            }
        }
    }
    matched
}

pub(super) fn verify_bearer_token(headers: &HeaderMap, api_token: &str) -> bool {
    if api_token.is_empty() {
        return false;
    }
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let Some(first) = values.next() else {
        return false;
    };
    if values.next().is_some() {
        return false;
    }
    first
        .to_str()
        .ok()
        .and_then(|s| s.strip_prefix("Bearer "))
        .is_some_and(|t| constant_time_eq(t.as_bytes(), api_token.as_bytes()))
}

pub(super) fn verify_session_cookie(
    st: &ApiState,
    headers: &HeaderMap,
    auth_cfg: &AuthConfig,
) -> bool {
    let Some(token) = extract_session_cookie(headers) else {
        return false;
    };
    let expected_fp = auth_credentials_fingerprint(auth_cfg);
    let now = Utc::now();
    let mut sessions = st.auth_sessions.lock();
    let Some(session) = sessions.get(token) else {
        return false;
    };
    if session.is_expired(now) || !constant_time_eq(&session.auth_fingerprint, &expected_fp) {
        sessions.remove(token);
        false
    } else {
        true
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::api::test_support::build_test_api_state;
    use crate::models::AppConfig;
    use axum::http::HeaderValue;

    #[test]
    fn is_https_request_checks_uri_and_proxy_headers() {
        let headers = HeaderMap::new();
        assert!(is_https_request(
            &headers,
            &"https://example.com/api".parse().unwrap()
        ));
        assert!(is_https_request(
            &headers,
            &"HTTPS://example.com/api".parse().unwrap()
        ));
        assert!(!is_https_request(
            &headers,
            &"http://example.com/api".parse().unwrap()
        ));

        let http_uri: Uri = "/api/auth/login".parse().unwrap();

        let mut xfp_https = HeaderMap::new();
        xfp_https.insert(
            "x-forwarded-proto",
            HeaderValue::from_static(" HTTPS , http "),
        );
        assert!(is_https_request(&xfp_https, &http_uri));

        let mut xfp_http_first = HeaderMap::new();
        xfp_http_first.insert("x-forwarded-proto", HeaderValue::from_static("http, https"));
        assert!(!is_https_request(&xfp_http_first, &http_uri));

        let mut fwd_quoted = HeaderMap::new();
        fwd_quoted.insert(
            header::FORWARDED,
            HeaderValue::from_static(
                r#"for=192.0.2.1;PROTO="HTTPS";host=a.example, for=10.0.0.1;proto=http"#,
            ),
        );
        assert!(is_https_request(&fwd_quoted, &http_uri));

        let mut fwd_http_outer = HeaderMap::new();
        fwd_http_outer.insert(
            header::FORWARDED,
            HeaderValue::from_static(
                "for=192.0.2.1;malformed;proto=http, for=10.0.0.1;proto=https",
            ),
        );
        assert!(!is_https_request(&fwd_http_outer, &http_uri));

        let mut non_utf8 = HeaderMap::new();
        non_utf8.insert(
            "x-forwarded-proto",
            HeaderValue::from_bytes(b"\xff\xfe").unwrap(),
        );
        non_utf8.insert(
            header::FORWARDED,
            HeaderValue::from_bytes(b"proto=\xff").unwrap(),
        );
        assert!(!is_https_request(&non_utf8, &http_uri));
    }

    #[test]
    fn build_and_extract_session_cookie_edge_cases() {
        let plain = build_session_cookie("tok-123", 3600, false);
        let plain_str = plain.to_str().unwrap();
        assert!(plain_str.contains("strmflow_session=tok-123"));
        assert!(plain_str.contains("HttpOnly"));
        assert!(plain_str.contains("SameSite=Lax"));
        assert!(plain_str.contains("Max-Age=3600"));
        assert!(!plain_str.contains("Secure"));

        let secure = build_session_cookie("", 0, true);
        let secure_str = secure.to_str().unwrap();
        assert!(secure_str.contains("strmflow_session=;"));
        assert!(secure_str.contains("Max-Age=0"));
        assert!(secure_str.ends_with("; Secure"));

        let negative_max_age = build_session_cookie("", -42, false);
        assert!(negative_max_age.to_str().unwrap().contains("Max-Age=0"));

        let mut headers = HeaderMap::new();
        assert_eq!(extract_session_cookie(&headers), None);

        headers.append(
            header::COOKIE,
            HeaderValue::from_bytes(b"strmflow_session=\xff\xfe").unwrap(),
        );
        headers.append(
            header::COOKIE,
            HeaderValue::from_static(
                "other_strmflow_session=wrong; malformed_entry; strmflow_session=   ",
            ),
        );
        headers.append(
            header::COOKIE,
            HeaderValue::from_static("foo=bar; strmflow_session=abc=def== ; baz=1"),
        );
        assert_eq!(extract_session_cookie(&headers), Some("abc=def=="));
    }

    #[test]
    fn verify_bearer_token_fails_closed_on_empty_duplicate_and_malformed_headers() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer secret-tok"),
        );
        assert!(verify_bearer_token(&headers, "secret-tok"));
        assert!(!verify_bearer_token(&headers, ""));
        assert!(!verify_bearer_token(&headers, "other-tok"));

        // Duplicate Authorization headers must fail closed even when one matches.
        headers.append(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer decoy-tok"),
        );
        assert!(!verify_bearer_token(&headers, "secret-tok"));

        // Non-UTF-8 Authorization header fails closed.
        let mut non_utf8 = HeaderMap::new();
        non_utf8.insert(
            header::AUTHORIZATION,
            HeaderValue::from_bytes(b"Bearer \xff\xfe").unwrap(),
        );
        assert!(!verify_bearer_token(&non_utf8, "secret-tok"));

        // Wrong scheme or extra leading space fails closed.
        let mut wrong_scheme = HeaderMap::new();
        wrong_scheme.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("bearer secret-tok"),
        );
        assert!(!verify_bearer_token(&wrong_scheme, "secret-tok"));
    }

    #[test]
    fn credentials_fingerprint_prevents_boundary_collisions_and_token_is_unique() {
        let a = AuthConfig {
            enabled: true,
            username: "ab".into(),
            password: "c".into(),
            api_token: "d".into(),
        };
        let b = AuthConfig {
            enabled: true,
            username: "a".into(),
            password: "bc".into(),
            api_token: "d".into(),
        };
        assert_eq!(
            auth_credentials_fingerprint(&a),
            auth_credentials_fingerprint(&a)
        );
        assert_ne!(
            auth_credentials_fingerprint(&a),
            auth_credentials_fingerprint(&b)
        );

        let tok1 = generate_session_token();
        let tok2 = generate_session_token();
        assert_eq!(tok1.len(), 43);
        assert_ne!(tok1, tok2);
        assert!(!tok1.contains('='));
    }

    #[test]
    fn verify_session_cookie_evicts_fingerprint_mismatch_and_unknown_tokens() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut cfg = AppConfig::default();
        cfg.auth.enabled = true;
        cfg.auth.username = "admin".into();
        cfg.auth.password = "secret-v1".into();
        cfg.auth.api_token = "token-v1".into();
        let state = build_test_api_state(tmp.path(), &cfg);

        let now = Utc::now();
        state.auth_sessions.lock().insert(
            "sess-fp".to_string(),
            AuthSession {
                auth_fingerprint: auth_credentials_fingerprint(&cfg.auth),
                created_at: now,
                expires_at: now + chrono::Duration::seconds(300),
            },
        );

        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("strmflow_session=sess-fp"),
        );
        assert!(verify_session_cookie(&state, &headers, &cfg.auth));

        // Rotate password and confirm the stale session is rejected and evicted.
        let mut rotated = cfg.auth.clone();
        rotated.password = "secret-v2".into();
        assert!(!verify_session_cookie(&state, &headers, &rotated));
        assert!(!state.auth_sessions.lock().contains_key("sess-fp"));

        // Unknown cookie token fails closed without panicking.
        let mut unknown = HeaderMap::new();
        unknown.insert(
            header::COOKIE,
            HeaderValue::from_static("strmflow_session=does-not-exist"),
        );
        assert!(!verify_session_cookie(&state, &unknown, &cfg.auth));
    }

    #[test]
    fn extract_session_cookie_fails_closed_on_conflicting_duplicates_and_builder_never_panics() {
        let mut conflicting = HeaderMap::new();
        conflicting.insert(
            header::COOKIE,
            HeaderValue::from_static("strmflow_session=tok-a; strmflow_session=tok-b"),
        );
        assert_eq!(extract_session_cookie(&conflicting), None);

        let mut identical = HeaderMap::new();
        identical.append(
            header::COOKIE,
            HeaderValue::from_static("strmflow_session=tok-same"),
        );
        identical.append(
            header::COOKIE,
            HeaderValue::from_static("strmflow_session=tok-same"),
        );
        assert_eq!(extract_session_cookie(&identical), Some("tok-same"));

        // Invalid header characters fall back to a clearing Set-Cookie instead of panicking.
        let fallback_plain = build_session_cookie("bad\r\nvalue", 3600, false);
        assert_eq!(
            fallback_plain.to_str().unwrap(),
            "strmflow_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"
        );
        let fallback_secure = build_session_cookie("bad\nvalue", 3600, true);
        assert_eq!(
            fallback_secure.to_str().unwrap(),
            "strmflow_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0; Secure"
        );
    }
}
