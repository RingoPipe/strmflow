use super::sanitize::{is_health_probe_path, sanitize_request_path, REQUEST_ID_HEADER};
use super::span::{HealthProbeResponse, RequestIdExt};
use axum::http::{HeaderValue, Request, Response};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use tower::Service;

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
        let is_probe = is_health_probe_path(sanitize_request_path(req.uri()));
        let request_id = req.extensions().get::<RequestIdExt>().cloned();
        let fut = self.inner.call(req);
        Box::pin(async move {
            let mut resp = fut.await?;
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
