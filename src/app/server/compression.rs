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
}
