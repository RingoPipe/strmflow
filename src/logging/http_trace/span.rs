use super::sanitize::sanitize_request_path_for_log;
use axum::http::{Request, Response};
use std::time::Duration;
use tracing::Span;

#[derive(Clone, Debug)]
pub(super) struct RequestIdExt(pub(super) String);

#[derive(Clone, Copy, Debug)]
pub(super) struct HealthProbeResponse;

#[derive(Clone, Debug)]
pub(super) struct RequestAuditMeta {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) is_write: bool,
    pub(super) is_polling_get: bool,
}

const SLOW_HTTP_REQUEST_MS: u64 = 1_000;

pub(super) fn make_span<B>(request: &Request<B>) -> Span {
    let method = request.method();
    let path = sanitize_request_path_for_log(request.uri());
    let request_id = request
        .extensions()
        .get::<RequestIdExt>()
        .map_or("-", |r| r.0.as_str());
    tracing::info_span!(
        "http_request",
        method = %method,
        path = %path,
        request_id = %request_id,
    )
}

pub(super) fn on_response(response: &Response<axum::body::Body>, latency: Duration, _span: &Span) {
    let status = response.status().as_u16();
    let latency_ms = u64::try_from(latency.as_millis()).unwrap_or(u64::MAX);
    let is_probe = response.extensions().get::<HealthProbeResponse>().is_some();
    let audit = response.extensions().get::<RequestAuditMeta>();
    let method = audit.map_or("", |m| m.method.as_str());
    let path = audit.map_or("", |m| m.path.as_str());
    if status >= 500 {
        tracing::error!(
            method = method,
            path = path,
            status = status,
            latency_ms = latency_ms,
            "http request completed"
        );
    } else if status >= 400 {
        tracing::warn!(
            method = method,
            path = path,
            status = status,
            latency_ms = latency_ms,
            "http request completed"
        );
    } else if is_probe {
        tracing::debug!(
            method = method,
            path = path,
            status = status,
            latency_ms = latency_ms,
            "http request completed"
        );
    } else if let Some(meta) = audit {
        if meta.is_polling_get && latency_ms < SLOW_HTTP_REQUEST_MS {
            tracing::trace!(
                method = method,
                path = path,
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        } else if latency_ms >= SLOW_HTTP_REQUEST_MS {
            tracing::warn!(
                method = method,
                path = path,
                status = status,
                latency_ms = latency_ms,
                "slow http request completed"
            );
        } else if meta.is_write {
            tracing::info!(
                method = method,
                path = path,
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        } else {
            tracing::debug!(
                method = method,
                path = path,
                status = status,
                latency_ms = latency_ms,
                "http request completed"
            );
        }
    } else {
        tracing::info!(
            status = status,
            latency_ms = latency_ms,
            "http request completed"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::build_http_trace_layer;
    use axum::http::StatusCode;
    use axum::{routing::get, Router};
    use parking_lot::Mutex;
    use std::sync::Arc;
    use tower::ServiceExt;
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    struct CaptureBuf(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for CaptureBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureBuf {
        type Writer = CaptureBuf;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[tokio::test]
    async fn test_make_span_fallback_and_3xx_info_204_probe_debug() {
        let buf = CaptureBuf::default();
        let sub = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("debug"))
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(buf.clone()),
            );
        let _guard = tracing::subscriber::set_default(sub);

        // Request without RequestIdExt falls back to "-" in the span.
        let bare_req = Request::builder()
            .uri("/bare?secret=1")
            .body(axum::body::Body::empty())
            .unwrap();
        let span = make_span(&bare_req);
        let _entered = span.enter();
        let resp_302 = Response::builder()
            .status(StatusCode::FOUND)
            .body(axum::body::Body::empty())
            .unwrap();
        on_response(&resp_302, Duration::from_millis(7), &span);
        drop(_entered);

        let out = String::from_utf8(buf.0.lock().clone()).unwrap();
        let lines: Vec<serde_json::Value> = out
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["level"].as_str(), Some("INFO"));
        assert_eq!(lines[0]["fields"]["status"].as_u64(), Some(302));
        assert_eq!(lines[0]["span"]["request_id"].as_str(), Some("-"));
        assert_eq!(lines[0]["span"]["path"].as_str(), Some("/bare"));

        // Cloned HttpTraceLayer logs 204 on /healthz at DEBUG level.
        buf.0.lock().clear();
        let layer = build_http_trace_layer().clone();
        let app = Router::new()
            .route("/healthz", get(|| async { StatusCode::NO_CONTENT }))
            .layer(layer);
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
        let probe_out = String::from_utf8(buf.0.lock().clone()).unwrap();
        let probe_lines: Vec<serde_json::Value> = probe_out
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(probe_lines.len(), 1);
        assert_eq!(probe_lines[0]["level"].as_str(), Some("DEBUG"));
        assert_eq!(probe_lines[0]["fields"]["status"].as_u64(), Some(204));
    }

    #[test]
    fn test_http_audit_grading_for_polling_read_write_and_slow() {
        let buf = CaptureBuf::default();
        let sub = tracing_subscriber::registry()
            .with(tracing_subscriber::EnvFilter::new("trace"))
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(buf.clone()),
            );
        let _guard = tracing::subscriber::set_default(sub);

        let dummy_req = Request::builder()
            .uri("/api/overview")
            .body(axum::body::Body::empty())
            .unwrap();
        let span = make_span(&dummy_req);

        let mut polling_resp = Response::builder()
            .status(StatusCode::OK)
            .body(axum::body::Body::empty())
            .unwrap();
        polling_resp.extensions_mut().insert(RequestAuditMeta {
            method: "GET".to_string(),
            path: "/api/overview".to_string(),
            is_write: false,
            is_polling_get: true,
        });
        on_response(&polling_resp, Duration::from_millis(12), &span);

        let mut write_resp = Response::builder()
            .status(StatusCode::OK)
            .body(axum::body::Body::empty())
            .unwrap();
        write_resp.extensions_mut().insert(RequestAuditMeta {
            method: "POST".to_string(),
            path: "/api/tasks".to_string(),
            is_write: true,
            is_polling_get: false,
        });
        on_response(&write_resp, Duration::from_millis(25), &span);

        let mut slow_resp = Response::builder()
            .status(StatusCode::OK)
            .body(axum::body::Body::empty())
            .unwrap();
        slow_resp.extensions_mut().insert(RequestAuditMeta {
            method: "GET".to_string(),
            path: "/api/media-catalog".to_string(),
            is_write: false,
            is_polling_get: false,
        });
        on_response(&slow_resp, Duration::from_millis(1250), &span);

        let mut read_resp = Response::builder()
            .status(StatusCode::OK)
            .body(axum::body::Body::empty())
            .unwrap();
        read_resp.extensions_mut().insert(RequestAuditMeta {
            method: "GET".to_string(),
            path: "/api/tasks".to_string(),
            is_write: false,
            is_polling_get: false,
        });
        on_response(&read_resp, Duration::from_millis(18), &span);

        let out = String::from_utf8(buf.0.lock().clone()).unwrap();
        let lines: Vec<serde_json::Value> = out
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["level"].as_str(), Some("TRACE"));
        assert_eq!(lines[1]["level"].as_str(), Some("INFO"));
        assert_eq!(lines[2]["level"].as_str(), Some("WARN"));
        assert_eq!(lines[3]["level"].as_str(), Some("DEBUG"));
    }
}
