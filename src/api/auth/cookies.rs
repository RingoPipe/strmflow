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
    let mut cookie = format!(
        "{}={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
        SESSION_COOKIE_NAME, value, max_age_secs
    );
    if secure {
        cookie.push_str("; Secure");
    }
    header::HeaderValue::from_str(&cookie).expect("valid Set-Cookie header value")
}

pub(super) fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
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
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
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
    let Some(session) = sessions.get(&token) else {
        return false;
    };
    if session.is_expired(now) || !constant_time_eq(&session.auth_fingerprint, &expected_fp) {
        sessions.remove(&token);
        return false;
    }
    true
}
