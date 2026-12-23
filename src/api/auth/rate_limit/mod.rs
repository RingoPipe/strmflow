mod limiter;
mod state;

use axum::{
    extract::ConnectInfo,
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

pub const LOGIN_VERIFY_CONCURRENCY: usize = 4;

pub use limiter::LoginRateLimiter;
#[cfg(test)]
pub(super) use state::{LoginRateLimits, LOGIN_PER_IP_MAX_FAILURES};

pub(super) fn normalize_peer_ip(connect_info: Option<ConnectInfo<SocketAddr>>) -> IpAddr {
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

pub(super) fn login_rate_limited_response(retry_after_secs: u64) -> Response {
    let retry_after = retry_after_secs.max(1);
    let mut resp = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "error": "登录尝试过于频繁，请稍后再试",
            "retry_after_seconds": retry_after
        })),
    )
        .into_response();
    if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, val);
    }
    resp
}
