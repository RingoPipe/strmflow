use super::response_tag::ResponseTagService;
use super::sanitize::resolve_request_id;
use super::span::{make_span, on_response, RequestIdExt};
use axum::http::{Request, Response};
use std::marker::PhantomData;
use std::task::{Context, Poll};
use std::time::Duration;
use tower::{Layer, Service};
use tower_http::classify::{ServerErrorsAsFailures, SharedClassifier};
use tower_http::trace::{Trace, TraceLayer};
use tracing::Span;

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
