use axum::{
    body::Body,
    http::{header, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};

const RAW_FILE_CSP: &str = "default-src 'none'; sandbox";

pub(super) enum AcceptRangesMode {
    BytesOnly,
    BytesOrNone,
}

pub(super) struct DownloadResponseParts {
    pub(super) status: StatusCode,
    pub(super) content_type: String,
    pub(super) filename: String,
    pub(super) body: Body,
    pub(super) accept_ranges: bool,
    pub(super) content_range: Option<String>,
    pub(super) content_length: Option<u64>,
    pub(super) accept_ranges_mode: AcceptRangesMode,
}

pub(in crate::api::filemanager) fn build_attachment_disposition(filename: &str) -> HeaderValue {
    let cleaned_name: String = filename
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .take(180)
        .collect();
    let effective_name = if cleaned_name.trim().is_empty() {
        "download.bin"
    } else {
        cleaned_name.as_str()
    };
    let ascii_fallback: String = effective_name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && !matches!(c, '"' | '\\' | ';' | '/') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let encoded = utf8_percent_encode(effective_name, NON_ALPHANUMERIC);
    let fallback = if ascii_fallback.is_empty() {
        "download.bin"
    } else {
        ascii_fallback.as_str()
    };
    let value = format!(
        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
        fallback, encoded
    );
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

pub(in crate::api::filemanager) fn is_safe_raster_image_content_type(ctype: &str) -> bool {
    let media_type = ctype.split(';').next().unwrap_or("").trim();
    media_type.eq_ignore_ascii_case("image/jpeg")
        || media_type.eq_ignore_ascii_case("image/png")
        || media_type.eq_ignore_ascii_case("image/webp")
        || media_type.eq_ignore_ascii_case("image/gif")
        || media_type.eq_ignore_ascii_case("image/avif")
}

pub(super) fn build_raw_file_response(body: Body, ctype: String) -> Response {
    let is_raster = is_safe_raster_image_content_type(&ctype);
    let mut resp = (
        [
            (header::CONTENT_TYPE, ctype),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CONTENT_SECURITY_POLICY, RAW_FILE_CSP.to_string()),
        ],
        body,
    )
        .into_response();
    if !is_raster {
        resp.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment"),
        );
    }
    resp
}

pub(super) fn build_download_stream_response(dl: DownloadResponseParts) -> Response {
    let mut resp = (
        dl.status,
        [
            (header::CONTENT_TYPE, dl.content_type),
            (header::CACHE_CONTROL, "no-store, no-transform".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CONTENT_SECURITY_POLICY, RAW_FILE_CSP.to_string()),
        ],
        dl.body,
    )
        .into_response();
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        build_attachment_disposition(&dl.filename),
    );
    resp.headers_mut().insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    match dl.accept_ranges_mode {
        AcceptRangesMode::BytesOnly => {
            if dl.accept_ranges {
                resp.headers_mut()
                    .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
            }
        }
        AcceptRangesMode::BytesOrNone => {
            resp.headers_mut().insert(
                header::ACCEPT_RANGES,
                HeaderValue::from_static(if dl.accept_ranges { "bytes" } else { "none" }),
            );
        }
    }
    if let Some(cr) = dl.content_range {
        if let Ok(hv) = HeaderValue::from_str(&cr) {
            resp.headers_mut().insert(header::CONTENT_RANGE, hv);
        }
    }
    if let Some(len) = dl.content_length {
        if let Ok(hv) = HeaderValue::from_str(&len.to_string()) {
            resp.headers_mut().insert(header::CONTENT_LENGTH, hv);
        }
    }
    resp
}
