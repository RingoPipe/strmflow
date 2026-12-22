use super::{err_resp, ApiResult, ApiState};
use crate::models::*;
use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{header, HeaderMap, HeaderValue, Request, StatusCode, Uri},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

pub(super) fn public_router() -> Router<ApiState> {
    Router::new()
        .route("/api/auth/login", post(auth_login))
        .route("/api/auth/logout", post(auth_logout))
        .route("/api/auth/status", get(auth_status))
}

const SESSION_COOKIE_NAME: &str = "strmflow_session";
const SESSION_TTL_SECS: i64 = 7 * 24 * 60 * 60;
const MAX_ACTIVE_SESSIONS: usize = 128;
pub const LOGIN_VERIFY_CONCURRENCY: usize = 4;
const LOGIN_PER_IP_WINDOW: Duration = Duration::from_secs(300);
const LOGIN_PER_IP_MAX_FAILURES: usize = 5;
const LOGIN_BASE_LOCKOUT_SECS: u64 = 15;
const LOGIN_MAX_LOCKOUT_SECS: u64 = 900;
const LOGIN_GLOBAL_WINDOW: Duration = Duration::from_secs(60);
const LOGIN_GLOBAL_MAX_FAILURES: usize = 30;
const LOGIN_GLOBAL_LOCKOUT_SECS: u64 = 30;
const LOGIN_MAX_TRACKED_IPS: usize = 4096;
const LOGIN_PRUNE_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
struct LoginAttemptState {
    failures: VecDeque<Instant>,
    locked_until: Option<Instant>,
    last_seen: Instant,
}

impl LoginAttemptState {
    fn prune_failures(&mut self, now: Instant, window: Duration) {
        while let Some(&oldest) = self.failures.front() {
            if now.saturating_duration_since(oldest) >= window {
                self.failures.pop_front();
            } else {
                break;
            }
        }
        if self.locked_until.is_some_and(|until| until <= now) {
            self.locked_until = None;
        }
    }

    fn is_expired(&self, now: Instant, window: Duration) -> bool {
        let locked = self.locked_until.is_some_and(|until| until > now);
        if locked {
            return false;
        }
        self.failures
            .back()
            .is_none_or(|&latest| now.saturating_duration_since(latest) >= window)
    }
}

#[derive(Debug)]
pub struct LoginRateLimiter {
    per_ip: HashMap<IpAddr, LoginAttemptState>,
    global_failures: VecDeque<Instant>,
    global_locked_until: Option<Instant>,
    last_pruned: Instant,
    per_ip_window: Duration,
    per_ip_max_failures: usize,
    base_lockout_secs: u64,
    max_lockout_secs: u64,
    global_window: Duration,
    global_max_failures: usize,
    global_lockout_secs: u64,
    max_entries: usize,
    prune_interval: Duration,
}

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::with_limits(
            LOGIN_PER_IP_WINDOW,
            LOGIN_PER_IP_MAX_FAILURES,
            LOGIN_BASE_LOCKOUT_SECS,
            LOGIN_MAX_LOCKOUT_SECS,
            LOGIN_GLOBAL_WINDOW,
            LOGIN_GLOBAL_MAX_FAILURES,
            LOGIN_GLOBAL_LOCKOUT_SECS,
            LOGIN_MAX_TRACKED_IPS,
            LOGIN_PRUNE_INTERVAL,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with_limits(
        per_ip_window: Duration,
        per_ip_max_failures: usize,
        base_lockout_secs: u64,
        max_lockout_secs: u64,
        global_window: Duration,
        global_max_failures: usize,
        global_lockout_secs: u64,
        max_entries: usize,
        prune_interval: Duration,
    ) -> Self {
        Self {
            per_ip: HashMap::new(),
            global_failures: VecDeque::new(),
            global_locked_until: None,
            last_pruned: Instant::now(),
            per_ip_window,
            per_ip_max_failures,
            base_lockout_secs,
            max_lockout_secs,
            global_window,
            global_max_failures,
            global_lockout_secs,
            max_entries: max_entries.max(1),
            prune_interval,
        }
    }

    fn remaining_retry_after_secs(until: Instant, now: Instant) -> Option<u64> {
        if until <= now {
            return None;
        }
        let rem = until.saturating_duration_since(now);
        let secs = rem.as_secs() + u64::from(rem.subsec_nanos() > 0);
        Some(secs.max(1))
    }

    fn prune_global(&mut self, now: Instant) {
        while let Some(&oldest) = self.global_failures.front() {
            if now.saturating_duration_since(oldest) >= self.global_window {
                self.global_failures.pop_front();
            } else {
                break;
            }
        }
        if self.global_locked_until.is_some_and(|until| until <= now) {
            self.global_locked_until = None;
        }
    }

    fn prune_expired(&mut self, now: Instant) {
        let window = self.per_ip_window;
        self.per_ip.retain(|_, state| {
            state.prune_failures(now, window);
            !state.is_expired(now, window)
        });
        self.prune_global(now);
        self.last_pruned = now;
    }

    fn maybe_prune(&mut self, now: Instant) {
        if now.saturating_duration_since(self.last_pruned) >= self.prune_interval {
            self.prune_expired(now);
        }
    }

    fn evict_to_capacity(&mut self, now: Instant, target_cap: usize) {
        if self.per_ip.len() <= target_cap {
            return;
        }
        self.prune_expired(now);
        while self.per_ip.len() > target_cap {
            // Prefer evicting the oldest unlocked entry so distributed noise cannot flush locked IPs.
            let victim = self
                .per_ip
                .iter()
                .min_by(|(ip_a, state_a), (ip_b, state_b)| {
                    let locked_a = state_a.locked_until.is_some_and(|u| u > now);
                    let locked_b = state_b.locked_until.is_some_and(|u| u > now);
                    locked_a
                        .cmp(&locked_b)
                        .then_with(|| state_a.last_seen.cmp(&state_b.last_seen))
                        .then_with(|| ip_a.cmp(ip_b))
                })
                .map(|(ip, _)| *ip);
            let Some(ip) = victim else {
                break;
            };
            self.per_ip.remove(&ip);
        }
    }

    pub fn check_throttled(&mut self, ip: IpAddr, now: Instant) -> Option<u64> {
        self.maybe_prune(now);
        self.prune_global(now);

        let global_wait = self
            .global_locked_until
            .and_then(|until| Self::remaining_retry_after_secs(until, now));

        let ip_wait = self.per_ip.get_mut(&ip).and_then(|state| {
            state.prune_failures(now, self.per_ip_window);
            state
                .locked_until
                .and_then(|until| Self::remaining_retry_after_secs(until, now))
        });

        match (global_wait, ip_wait) {
            (Some(g), Some(i)) => Some(g.max(i)),
            (Some(g), None) => Some(g),
            (None, Some(i)) => Some(i),
            (None, None) => None,
        }
    }

    pub fn record_failure(&mut self, ip: IpAddr, now: Instant) {
        self.maybe_prune(now);
        if !self.per_ip.contains_key(&ip) && self.per_ip.len() >= self.max_entries {
            self.evict_to_capacity(now, self.max_entries.saturating_sub(1));
        }

        let per_ip_window = self.per_ip_window;
        let per_ip_max_failures = self.per_ip_max_failures;
        let base_lockout_secs = self.base_lockout_secs;
        let max_lockout_secs = self.max_lockout_secs;

        let entry = self.per_ip.entry(ip).or_insert_with(|| LoginAttemptState {
            failures: VecDeque::new(),
            locked_until: None,
            last_seen: now,
        });
        entry.prune_failures(now, per_ip_window);
        entry.failures.push_back(now);
        entry.last_seen = now;

        if entry.failures.len() >= per_ip_max_failures {
            let excess = (entry.failures.len() - per_ip_max_failures).min(10) as u32;
            let lockout_secs = base_lockout_secs
                .saturating_mul(1u64 << excess)
                .min(max_lockout_secs);
            let new_until = now + Duration::from_secs(lockout_secs);
            entry.locked_until = Some(
                entry
                    .locked_until
                    .map_or(new_until, |existing| existing.max(new_until)),
            );
        }

        self.prune_global(now);
        self.global_failures.push_back(now);
        if self.global_failures.len() >= self.global_max_failures {
            let new_global_until = now + Duration::from_secs(self.global_lockout_secs);
            self.global_locked_until = Some(
                self.global_locked_until
                    .map_or(new_global_until, |existing| existing.max(new_global_until)),
            );
        }
    }

    pub fn record_success(&mut self, ip: IpAddr) {
        self.per_ip.remove(&ip);
    }
}

impl Default for LoginRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_peer_ip(connect_info: Option<ConnectInfo<SocketAddr>>) -> IpAddr {
    match connect_info {
        Some(ConnectInfo(addr)) => match addr.ip() {
            IpAddr::V4(v4) => IpAddr::V4(v4),
            IpAddr::V6(v6) => v6
                .to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6)),
        },
        None => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
    }
}

fn login_rate_limited_response(retry_after_secs: u64) -> Response {
    let retry_after = retry_after_secs.max(1);
    let mut resp = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "error": "Too many login attempts; please try again later",
            "retry_after_seconds": retry_after
        })),
    )
        .into_response();
    if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, val);
    }
    resp
}

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub auth_fingerprint: [u8; 32],
    pub created_at: chrono::DateTime<Utc>,
    pub expires_at: chrono::DateTime<Utc>,
}

impl AuthSession {
    fn is_expired(&self, now: chrono::DateTime<Utc>) -> bool {
        now >= self.expires_at
    }
}

fn generate_session_token() -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use rand::{rngs::OsRng, RngCore};

    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(super) fn auth_credentials_fingerprint(auth: &AuthConfig) -> [u8; 32] {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for field in [&auth.username, &auth.password, &auth.api_token] {
        hasher.update((field.len() as u64).to_be_bytes());
        hasher.update(field.as_bytes());
    }
    hasher.finalize().into()
}

fn is_https_request(headers: &HeaderMap, uri: &Uri) -> bool {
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

fn build_session_cookie(value: &str, max_age_secs: i64, secure: bool) -> header::HeaderValue {
    let mut cookie = format!(
        "{}={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
        SESSION_COOKIE_NAME, value, max_age_secs
    );
    if secure {
        cookie.push_str("; Secure");
    }
    header::HeaderValue::from_str(&cookie).expect("valid Set-Cookie header value")
}

fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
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

fn is_state_changing_method(method: &axum::http::Method) -> bool {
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

fn url_matches_request_origin(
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

fn effective_request_host(headers: &HeaderMap) -> Option<&str> {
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

fn validate_csrf_same_origin(headers: &HeaderMap, uri: &Uri) -> bool {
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

fn verify_session_cookie(st: &ApiState, headers: &HeaderMap, auth_cfg: &AuthConfig) -> bool {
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

fn is_domain_restriction_exempt_path(path: &str) -> bool {
    matches!(path, "/healthz" | "/readyz" | "/metrics")
}

pub(super) async fn domain_restriction_middleware(
    State(st): State<ApiState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if is_domain_restriction_exempt_path(req.uri().path()) {
        return next.run(req).await;
    }
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Domain restriction middleware failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Domain restriction configuration unavailable",
            )
            .into_response();
        }
    };
    if !cfg.server.restrict_to_domain {
        return next.run(req).await;
    }
    let host_allowed = effective_request_host(req.headers())
        .is_some_and(|host| url_matches_request_origin(&cfg.server.public_url, host, None));
    if !host_allowed {
        return err_resp(
            StatusCode::FORBIDDEN,
            "Access restricted to configured public domain",
        )
        .into_response();
    }
    next.run(req).await
}

pub(super) async fn auth_guard_middleware(
    State(st): State<ApiState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Authentication guard failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Authentication configuration unavailable",
            )
            .into_response();
        }
    };
    if !cfg.auth.enabled {
        return next.run(req).await;
    }
    if cfg.auth.api_token.is_empty() {
        return err_resp(StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }
    let expected_token = cfg.auth.api_token.as_bytes();
    let header_ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|t| constant_time_eq(t.as_bytes(), expected_token))
        .unwrap_or(false);

    if header_ok {
        return next.run(req).await;
    }

    let cookie_ok = verify_session_cookie(&st, req.headers(), &cfg.auth);
    if cookie_ok {
        if is_state_changing_method(req.method())
            && !validate_csrf_same_origin(req.headers(), req.uri())
        {
            return err_resp(StatusCode::FORBIDDEN, "CSRF validation failed").into_response();
        }
        return next.run(req).await;
    }

    err_resp(StatusCode::UNAUTHORIZED, "Unauthorized").into_response()
}

#[derive(Deserialize)]
struct LoginReq {
    username: String,
    password: String,
}

async fn auth_status(
    State(st): State<ApiState>,
    headers: HeaderMap,
) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(|err| {
        tracing::error!("Failed to load configuration in auth_status: {}", err);
        err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Authentication configuration unavailable",
        )
    })?;
    let include_username = if !cfg.auth.enabled {
        true
    } else if cfg.auth.api_token.is_empty() {
        false
    } else {
        let expected_token = cfg.auth.api_token.as_bytes();
        let header_ok = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .map(|t| constant_time_eq(t.as_bytes(), expected_token))
            .unwrap_or(false);
        header_ok || verify_session_cookie(&st, &headers, &cfg.auth)
    };
    let brand_icon = normalize_brand_icon(&cfg.server.brand_icon);
    if include_username {
        Ok(Json(json!({
            "auth_enabled": cfg.auth.enabled,
            "username": cfg.auth.username,
            "brand_icon": brand_icon
        })))
    } else {
        Ok(Json(json!({
            "auth_enabled": cfg.auth.enabled,
            "brand_icon": brand_icon
        })))
    }
}

async fn auth_login(
    State(st): State<ApiState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    uri: Uri,
    Json(req): Json<LoginReq>,
) -> Response {
    let peer_ip = normalize_peer_ip(connect_info);
    if let Some(retry_after) = st
        .login_rate_limiter
        .lock()
        .check_throttled(peer_ip, Instant::now())
    {
        return login_rate_limited_response(retry_after);
    }

    let permit = match Arc::clone(&st.login_verify_semaphore).try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return login_rate_limited_response(1);
        }
    };

    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!("Failed to load configuration in auth_login: {}", err);
            return err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Authentication configuration unavailable",
            )
            .into_response();
        }
    };

    let username_ok = !req.username.is_empty()
        && !cfg.auth.username.is_empty()
        && constant_time_eq(req.username.as_bytes(), cfg.auth.username.as_bytes());
    let candidate_password = req.password;
    let stored_password = cfg.auth.password.clone();
    let password_ok = match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        verify_password(&candidate_password, &stored_password)
    })
    .await
    {
        Ok(ok) => ok,
        Err(err) => {
            tracing::error!("Password verification task failed in auth_login: {}", err);
            return err_resp(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Authentication verification failed",
            )
            .into_response();
        }
    };

    if username_ok && password_ok && !cfg.auth.api_token.is_empty() {
        st.login_rate_limiter.lock().record_success(peer_ip);
        let session_token = generate_session_token();
        let now = Utc::now();
        let session = AuthSession {
            auth_fingerprint: auth_credentials_fingerprint(&cfg.auth),
            created_at: now,
            expires_at: now + chrono::Duration::seconds(SESSION_TTL_SECS),
        };
        {
            let mut sessions = st.auth_sessions.lock();
            sessions.retain(|_, existing| !existing.is_expired(now));
            if sessions.len() >= MAX_ACTIVE_SESSIONS {
                if let Some(oldest_key) = sessions
                    .iter()
                    .min_by_key(|(_, entry)| entry.created_at)
                    .map(|(k, _)| k.clone())
                {
                    sessions.remove(&oldest_key);
                }
            }
            sessions.insert(session_token.clone(), session);
        }
        let secure = is_https_request(&headers, &uri);
        let mut resp = Json(json!({
            "ok": true,
            "username": cfg.auth.username
        }))
        .into_response();
        resp.headers_mut().append(
            header::SET_COOKIE,
            build_session_cookie(&session_token, SESSION_TTL_SECS, secure),
        );
        resp
    } else {
        st.login_rate_limiter
            .lock()
            .record_failure(peer_ip, Instant::now());
        err_resp(StatusCode::UNAUTHORIZED, "用户名或密码错误").into_response()
    }
}

async fn auth_logout(State(st): State<ApiState>, headers: HeaderMap, uri: Uri) -> Response {
    if let Some(token) = extract_session_cookie(&headers) {
        if !validate_csrf_same_origin(&headers, &uri) {
            return err_resp(StatusCode::FORBIDDEN, "CSRF validation failed").into_response();
        }
        st.auth_sessions.lock().remove(&token);
    }
    let secure = is_https_request(&headers, &uri);
    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut()
        .append(header::SET_COOKIE, build_session_cookie("", 0, secure));
    resp
}

#[cfg(test)]
#[path = "tests/auth.rs"]
mod tests;
