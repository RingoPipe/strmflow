use axum::http::{header::HeaderName, HeaderMap, HeaderValue, Request, Response, Uri};
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tower::{Layer, Service};
use tower_http::classify::{ServerErrorsAsFailures, SharedClassifier};
use tower_http::trace::{Trace, TraceLayer};
use tracing::Span;

pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");
const MAX_REQUEST_ID_LEN: usize = 128;

/// Returns only the path component of an HTTP URI, stripping any query string so sensitive
/// tokens (`code`, `token`, `api_key`, etc.) are never recorded in trace spans.
pub fn sanitize_request_path(uri: &Uri) -> &str {
    uri.path()
}

/// Validates an inbound `X-Request-Id` header value to prevent log and header injection.
pub fn sanitize_request_id(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_REQUEST_ID_LEN {
        return None;
    }
    if raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        Some(raw.to_string())
    } else {
        None
    }
}

fn resolve_request_id(headers: &HeaderMap) -> String {
    headers
        .get(&REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(sanitize_request_id)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
}

#[derive(Clone, Debug)]
struct RequestIdExt(String);

#[derive(Clone, Copy, Debug)]
struct HealthProbeResponse;

fn is_health_probe_path(path: &str) -> bool {
    matches!(path, "/healthz" | "/readyz" | "/metrics")
}

type InnerTraceLayer<B> = TraceLayer<
    SharedClassifier<ServerErrorsAsFailures>,
    fn(&Request<B>) -> Span,
    (),
    fn(&Response<axum::body::Body>, Duration, &Span),
    (),
    (),
    (),
>;

pub struct HttpTraceLayer<B> {
    trace: InnerTraceLayer<B>,
    _marker: PhantomData<fn(B)>,
}

impl<B> Clone for HttpTraceLayer<B> {
    fn clone(&self) -> Self {
        Self {
            trace: self.trace.clone(),
            _marker: PhantomData,
        }
    }
}

#[derive(Clone)]
pub struct ResponseTagService<S> {
    inner: S,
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

type InnerTraceService<S, B> = Trace<
    ResponseTagService<S>,
    SharedClassifier<ServerErrorsAsFailures>,
    fn(&Request<B>) -> Span,
    (),
    fn(&Response<axum::body::Body>, Duration, &Span),
    (),
    (),
    (),
>;

pub struct HttpTraceService<S, B> {
    inner: InnerTraceService<S, B>,
}

impl<S: Clone, B> Clone for HttpTraceService<S, B> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<S, B> Layer<S> for HttpTraceLayer<B>
where
    S: Service<Request<B>, Response = Response<axum::body::Body>>,
    S::Future: Send + 'static,
{
    type Service = HttpTraceService<S, B>;

    fn layer(&self, inner: S) -> Self::Service {
        HttpTraceService {
            inner: self.trace.layer(ResponseTagService { inner }),
        }
    }
}

impl<S, B> Service<Request<B>> for HttpTraceService<S, B>
where
    S: Service<Request<B>, Response = Response<axum::body::Body>>,
    S::Future: Send + 'static,
    S::Error: std::fmt::Display + 'static,
    B: axum::body::HttpBody + 'static,
{
    type Response = <InnerTraceService<S, B> as Service<Request<B>>>::Response;
    type Error = S::Error;
    type Future = <InnerTraceService<S, B> as Service<Request<B>>>::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: Request<B>) -> Self::Future {
        let request_id = resolve_request_id(req.headers());
        req.extensions_mut().insert(RequestIdExt(request_id));
        self.inner.call(req)
    }
}

/// Builds the HTTP `TraceLayer` logging method, sanitized path, request ID, response status,
/// and latency while echoing `X-Request-Id` and never logging raw query strings, authorization
/// headers, cookies, or webhook secrets.
pub fn build_http_trace_layer<B>() -> HttpTraceLayer<B> {
    fn make_span<B>(request: &Request<B>) -> Span {
        let method = request.method();
        let path = sanitize_request_path(request.uri());
        let request_id = request
            .extensions()
            .get::<RequestIdExt>()
            .map(|r| r.0.as_str())
            .unwrap_or("-");
        tracing::info_span!(
            "http_request",
            method = %method,
            path = %path,
            request_id = %request_id,
        )
    }

    fn on_response(response: &Response<axum::body::Body>, latency: Duration, _span: &Span) {
        let status = response.status().as_u16();
        let latency_ms = latency.as_millis() as u64;
        let is_probe = response.extensions().get::<HealthProbeResponse>().is_some();
        if status >= 500 {
            tracing::error!(
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        } else if status >= 400 {
            tracing::warn!(
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        } else if is_probe {
            tracing::debug!(
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        } else {
            tracing::info!(
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        }
    }

    // on_response is the single emitter for all HTTP responses; disable on_failure to prevent duplicate 5xx ERROR logs.
    let trace = TraceLayer::new_for_http()
        .make_span_with(make_span as fn(&Request<B>) -> Span)
        .on_request(())
        .on_response(on_response as fn(&Response<axum::body::Body>, Duration, &Span))
        .on_body_chunk(())
        .on_eos(())
        .on_failure(());

    HttpTraceLayer {
        trace,
        _marker: PhantomData,
    }
}
