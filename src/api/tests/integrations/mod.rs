mod emby_delete;
mod emby_enrichment;
mod emby_routing;
mod notifications;
mod rclone_mounts;
mod secret_binding;
mod ssrf;
mod webhooks;

use crate::api::*;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};

pub(super) async fn send_emby_webhook_request(
    state: ApiState,
    uri: &str,
    payload: serde_json::Value,
) -> StatusCode {
    let mut app = build_router(state);
    let req = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .expect("build webhook request");
    let resp = tower::Service::call(&mut app, req)
        .await
        .expect("webhook router call");
    resp.status()
}
