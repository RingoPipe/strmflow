use super::headers::{
    build_download_stream_response, build_raw_file_response, AcceptRangesMode,
    DownloadResponseParts,
};
use crate::api::{fm_err, ApiState};
use crate::filemanager;
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap},
    response::{IntoResponse, Response},
};

pub(in crate::api::filemanager) async fn fm_raw_file(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmPreviewQuery>,
) -> Response {
    match filemanager::open_raw_stream(&st.coord, &q).await {
        Ok((body, ctype)) => build_raw_file_response(body, ctype),
        Err(e) => fm_err(e).into_response(),
    }
}

pub(in crate::api::filemanager) async fn fm_download_file(
    State(st): State<ApiState>,
    headers: HeaderMap,
    Query(q): Query<filemanager::FmDownloadQuery>,
) -> Response {
    let range_hdr = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    match filemanager::open_download_stream(&st.coord, &q, range_hdr).await {
        Ok(dl) => build_download_stream_response(DownloadResponseParts {
            status: dl.status,
            content_type: dl.content_type,
            filename: dl.filename,
            body: dl.body,
            accept_ranges: dl.accept_ranges,
            content_range: dl.content_range,
            content_length: dl.content_length,
            accept_ranges_mode: AcceptRangesMode::BytesOnly,
        }),
        Err(e) => fm_err(e).into_response(),
    }
}
