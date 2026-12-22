#![warn(clippy::too_many_lines)]

mod cookies;
mod csrf;
mod handlers;
mod middleware;
mod rate_limit;

use super::ApiState;
use axum::{
    routing::{get, post},
    Router,
};

pub use cookies::AuthSession;
pub use rate_limit::{LoginRateLimiter, LOGIN_VERIFY_CONCURRENCY};

pub(super) use middleware::{auth_guard_middleware, domain_restriction_middleware};

#[cfg(test)]
use crate::models::*;
#[cfg(test)]
use axum::extract::ConnectInfo;
#[cfg(test)]
use chrono::Utc;
#[cfg(test)]
use cookies::{
    auth_credentials_fingerprint, MAX_ACTIVE_SESSIONS, SESSION_COOKIE_NAME, SESSION_TTL_SECS,
};
#[cfg(test)]
use csrf::validate_csrf_same_origin;
#[cfg(test)]
use rate_limit::{LoginRateLimits, LOGIN_PER_IP_MAX_FAILURES};
#[cfg(test)]
use std::net::{IpAddr, Ipv4Addr};

pub(super) fn public_router() -> Router<ApiState> {
    Router::new()
        .route("/api/auth/login", post(handlers::auth_login))
        .route("/api/auth/logout", post(handlers::auth_logout))
        .route("/api/auth/status", get(handlers::auth_status))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/auth/mod.rs"]
mod tests;
