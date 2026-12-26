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
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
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

#[cfg(test)]
mod unit_tests {
    use super::*;
    use std::net::{Ipv6Addr, SocketAddrV4, SocketAddrV6};

    #[test]
    fn normalize_peer_ip_handles_none_ipv4_mapped_and_pure_ipv6() {
        assert_eq!(normalize_peer_ip(None), IpAddr::V4(Ipv4Addr::UNSPECIFIED));

        let v4 = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 10), 443));
        assert_eq!(
            normalize_peer_ip(Some(ConnectInfo(v4))),
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))
        );

        let mapped_v6 = Ipv4Addr::new(198, 51, 100, 7).to_ipv6_mapped();
        let mapped_addr = SocketAddr::V6(SocketAddrV6::new(mapped_v6, 12345, 0, 0));
        assert_eq!(
            normalize_peer_ip(Some(ConnectInfo(mapped_addr))),
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7))
        );

        let pure_v6: Ipv6Addr = "2001:db8::1".parse().unwrap();
        let pure_addr = SocketAddr::V6(SocketAddrV6::new(pure_v6, 12345, 0, 0));
        assert_eq!(
            normalize_peer_ip(Some(ConnectInfo(pure_addr))),
            IpAddr::V6(pure_v6)
        );
    }

    #[tokio::test]
    async fn login_rate_limited_response_clamps_zero_retry_after_to_one() {
        let resp = login_rate_limited_response(0);
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            resp.headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()),
            Some("1")
        );
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["retry_after_seconds"], 1);
    }
}
