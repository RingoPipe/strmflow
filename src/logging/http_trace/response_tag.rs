use super::sanitize::{
    is_health_probe_path, sanitize_request_path, sanitize_request_path_for_log, REQUEST_ID_HEADER,
};
use super::span::{HealthProbeResponse, RequestAuditMeta, RequestIdExt};
use axum::http::{HeaderValue, Method, Request, Response};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use tower::Service;

fn is_high_frequency_polling_get(method: &Method, path: &str) -> bool {
    if *method != Method::GET {
        return false;
    }
    matches!(
        path,
        "/api/jobs/active"
            | "/api/overview"
            | "/api/events"
            | "/api/logs"
            | "/api/logs/recent"
            | "/api/logging/level"
            | "/api/health"
    ) || path.starts_with("/api/media-catalog/poster")
        || path.starts_with("/assets/")
        || path == "/"
        || path == "/favicon.ico"
}

#[derive(Clone)]
pub struct ResponseTagService<S> {
    pub(super) inner: S,
}

impl<S, B> Service<Request<B>> for ResponseTagService<S>
where
    S: Service<Request<B>, Response = Response<axum::body::Body>>,
    S::Future: Send + 'static,
{
    type Response = Response<axum::body::Body>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request<B>) -> Self::Future {
        let raw_path = sanitize_request_path(req.uri());
        let method = req.method().clone();
        let is_probe = is_health_probe_path(raw_path);
        let is_write = matches!(
            method,
            Method::POST | Method::PUT | Method::PATCH | Method::DELETE
        );
        let is_polling_get = is_high_frequency_polling_get(&method, raw_path);
        let audit_meta = RequestAuditMeta {
            method: method.as_str().to_string(),
            path: sanitize_request_path_for_log(req.uri()).into_owned(),
            is_write,
            is_polling_get,
        };
        let request_id = req.extensions().get::<RequestIdExt>().cloned();
        let fut = self.inner.call(req);
        Box::pin(async move {
            let mut resp = fut.await?;
            resp.extensions_mut().insert(audit_meta);
            if is_probe {
                resp.extensions_mut().insert(HealthProbeResponse);
            }
            if let Some(RequestIdExt(id)) = request_id {
                if let Ok(header_val) = HeaderValue::from_str(&id) {
                    resp.headers_mut().insert(REQUEST_ID_HEADER, header_val);
                }
            }
            Ok(resp)
        })
    }
}
