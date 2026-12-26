use super::super::ApiState;
use crate::models::constant_time_eq;
use axum::{
    body::Body,
    extract::{ConnectInfo, MatchedPath, State},
    http::{header, HeaderMap, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::net::SocketAddr;

pub(in crate::api) async fn record_http_metrics_for_future<Fut, Res>(
    method: &axum::http::Method,
    route: impl Into<String>,
    fut: Fut,
) -> Response
where
    Fut: std::future::Future<Output = Res>,
    Res: IntoResponse,
{
    let method = crate::metrics::normalize_http_method(method.as_str());
    let started = std::time::Instant::now();
    let resp = fut.await.into_response();
    let status_class = crate::metrics::http_status_class(resp.status().as_u16());
    crate::metrics::record_http_request(method, route.into(), status_class, started.elapsed());
    resp
}

pub(in crate::api) async fn http_metrics_middleware(req: Request<Body>, next: Next) -> Response {
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| "unmatched".to_string());

    // Exclude Prometheus self-scrapes from HTTP request metrics to avoid feedback loops.
    if route == "/metrics" {
        return next.run(req).await;
    }

    let method = req.method().clone();
    let mut resp = record_http_metrics_for_future(&method, route, next.run(req)).await;
    let build_id = current_server_build_header();
    resp.headers_mut().insert(
        axum::http::header::HeaderName::from_static("x-strmflow-build"),
        build_id,
    );
    resp
}

fn current_server_build_header() -> axum::http::HeaderValue {
    static BUILD_HEADER: std::sync::OnceLock<axum::http::HeaderValue> = std::sync::OnceLock::new();
    BUILD_HEADER
        .get_or_init(|| {
            let ver = env!("CARGO_PKG_VERSION");
            let commit = crate::updater::current_build_commit();
            let raw = if commit.is_empty() || commit == "unknown" {
                ver.to_string()
            } else {
                format!("{}-{}", ver, commit)
            };
            axum::http::HeaderValue::from_str(&raw)
                .unwrap_or_else(|_| axum::http::HeaderValue::from_static(ver))
        })
        .clone()
}

pub(super) async fn get_metrics(
    State(st): State<ApiState>,
    headers: HeaderMap,
    connect_info: Option<ConnectInfo<SocketAddr>>,
) -> Response {
    // Non-blocking read from in-memory RwLock config cache (never touches SQLite writer Mutex).
    let cfg = match st.coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                "Metrics endpoint failed to load configuration; rejecting request fail-closed: {}",
                err
            );
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    };

    let enabled = st
        .metrics_overrides
        .enabled
        .unwrap_or(cfg.server.metrics_enabled);
    if !enabled {
        return StatusCode::NOT_FOUND.into_response();
    }

    let is_loopback = connect_info
        .map(|ConnectInfo(addr)| match addr.ip() {
            std::net::IpAddr::V4(v4) => v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        })
        .unwrap_or(false);

    let loopback_only = st
        .metrics_overrides
        .loopback_only
        .unwrap_or(cfg.server.metrics_loopback_only);
    if loopback_only && !is_loopback {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let configured_metrics_token = st
        .metrics_overrides
        .token
        .as_deref()
        .unwrap_or(cfg.server.metrics_token.as_str())
        .trim();
    let required_token: Option<&str> = if !configured_metrics_token.is_empty() {
        Some(configured_metrics_token)
    } else if cfg.auth.enabled {
        // When no dedicated metrics_token is configured and auth is enabled,
        // require auth.api_token on all interfaces including loopback so local
        // reverse proxies (127.0.0.1/::1) cannot expose /metrics unauthenticated
        // (fails closed if auth.api_token is empty).
        Some(cfg.auth.api_token.trim())
    } else {
        None
    };

    if let Some(expected_token) = required_token {
        let mut auth_values = headers.get_all(header::AUTHORIZATION).iter();
        let provided = match (auth_values.next(), auth_values.next()) {
            (Some(first), None) => first.to_str().ok().and_then(|s| s.strip_prefix("Bearer ")),
            _ => None,
        };
        if expected_token.is_empty()
            || !provided
                .is_some_and(|tok| constant_time_eq(tok.as_bytes(), expected_token.as_bytes()))
        {
            return (
                StatusCode::UNAUTHORIZED,
                [
                    (header::WWW_AUTHENTICATE, "Bearer"),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                "Unauthorized",
            )
                .into_response();
        }
    }

    let wal_size = st.coord.db.wal_size_bytes_async().await;
    crate::metrics::refresh_scrape_gauges(st.coord.started_at, wal_size);
    let body = st.metrics_handle.render();
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "text/plain; version=0.0.4; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}
