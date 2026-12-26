use super::headers::{
    build_download_stream_response, build_raw_file_response, AcceptRangesMode,
    DownloadResponseParts,
};
use crate::api::{err_resp, fm_err, ApiState};
use crate::filemanager;
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};

const MAX_DOWNLOAD_ID_BYTES: usize = 128;
const MAX_DOWNLOAD_ITEM_BYTES: usize = 4096;

fn validate_download_target(
    medium: &str,
    drive_id: &str,
    item_id: &str,
) -> Result<(), Box<Response>> {
    if medium.len() > MAX_DOWNLOAD_ID_BYTES
        || medium.chars().any(char::is_control)
        || drive_id.len() > MAX_DOWNLOAD_ID_BYTES
        || drive_id.chars().any(char::is_control)
        || item_id.len() > MAX_DOWNLOAD_ITEM_BYTES
        || item_id.contains('\0')
    {
        return Err(Box::new(
            err_resp(
                StatusCode::BAD_REQUEST,
                "下载目标参数长度超限或包含非法字符",
            )
            .into_response(),
        ));
    }
    Ok(())
}

pub(in crate::api::filemanager) async fn fm_raw_file(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmPreviewQuery>,
) -> Response {
    if let Err(resp) = validate_download_target(&q.medium, &q.drive_id, &q.item_id) {
        return *resp;
    }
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
    if let Err(resp) = validate_download_target(&q.medium, &q.drive_id, &q.item_id) {
        return *resp;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_target_validator_rejects_nul_control_and_oversized_fields() {
        assert!(validate_download_target("local", "", "/media/a.jpg").is_ok());
        assert_eq!(
            validate_download_target("local", "", "/media/a\0b.jpg")
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_download_target("local\n", "", "/media/a.jpg")
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_download_target("local", "", &"a".repeat(MAX_DOWNLOAD_ITEM_BYTES + 1))
                .unwrap_err()
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
}
