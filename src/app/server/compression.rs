use tower_http::compression::predicate::{DefaultPredicate, Predicate};

#[derive(Clone, Default)]
pub(super) struct SkipBinaryDownloadsPredicate {
    inner: DefaultPredicate,
}

impl Predicate for SkipBinaryDownloadsPredicate {
    fn should_compress<B>(&self, response: &axum::http::Response<B>) -> bool
    where
        B: axum::body::HttpBody,
    {
        if response.status() == axum::http::StatusCode::PARTIAL_CONTENT {
            return false;
        }
        let headers = response.headers();
        if headers.contains_key(axum::http::header::CONTENT_DISPOSITION)
            || headers.contains_key(axum::http::header::ACCEPT_RANGES)
            || headers.contains_key(axum::http::header::CONTENT_RANGE)
        {
            return false;
        }
        self.inner.should_compress(response)
    }
}

#[cfg(test)]
mod compression_predicate_tests {
    use super::SkipBinaryDownloadsPredicate;
    use axum::body::Body;
    use axum::http::{header, Response, StatusCode};
    use tower_http::compression::predicate::Predicate;

    #[test]
    fn skips_downloads_and_range_responses_but_compresses_json() {
        let pred = SkipBinaryDownloadsPredicate::default();
        let payload = "x".repeat(128);

        let attachment = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/zip")
            .header(
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"demo.zip\"",
            )
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&attachment));

        let partial = Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, "video/x-matroska")
            .header(header::CONTENT_RANGE, "bytes 0-63/1024")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&partial));

        let rangeable = Response::builder()
            .status(StatusCode::OK)
            .header(header::ACCEPT_RANGES, "bytes")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&rangeable));

        let json_api = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload))
            .unwrap();
        assert!(pred.should_compress(&json_api));
    }

    #[test]
    fn skips_partial_content_inline_disposition_and_content_range_independently() {
        let pred = SkipBinaryDownloadsPredicate::default();
        let payload = "a".repeat(256);

        let partial_no_headers = Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&partial_no_headers));

        let content_range_only = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_RANGE, "bytes 0-127/256")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&content_range_only));

        let inline_disposition = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header(
                header::CONTENT_DISPOSITION,
                "inline; filename=\"data.json\"",
            )
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&inline_disposition));

        let accept_ranges_none = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/plain")
            .header(header::ACCEPT_RANGES, "none")
            .body(Body::from(payload))
            .unwrap();
        assert!(!pred.should_compress(&accept_ranges_none));
    }

    #[test]
    fn delegates_size_sse_grpc_and_image_responses_to_default_predicate() {
        let pred = SkipBinaryDownloadsPredicate::default();
        let payload = "b".repeat(256);

        let small_json = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_LENGTH, "8")
            .body(Body::from("{\"a\":1}\n"))
            .unwrap();
        assert!(!pred.should_compress(&small_json));

        let sse = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&sse));

        let grpc = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/grpc")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&grpc));

        let png_image = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .body(Body::from(payload.clone()))
            .unwrap();
        assert!(!pred.should_compress(&png_image));

        let no_content = Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(Body::empty())
            .unwrap();
        assert!(!pred.should_compress(&no_content));

        let plain_text = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Body::from(payload))
            .unwrap();
        assert!(pred.should_compress(&plain_text));
    }
}
