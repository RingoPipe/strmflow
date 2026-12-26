use super::super::ArchiveTokenStore;
use super::guard::{acquire_archive_download, archive_shutting_down_response};
use super::headers::{build_download_stream_response, AcceptRangesMode, DownloadResponseParts};
use crate::api::{err_resp, fm_err, ApiResult, ApiState};
use crate::filemanager;
use axum::{
    extract::{Extension, Path as AxumPath, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::Response,
    Json,
};
use std::sync::Arc;
use uuid::Uuid;

const MAX_ARCHIVE_ITEMS: usize = 2000;
const MAX_ARCHIVE_PATH_BYTES: usize = 4096;
const MAX_ARCHIVE_ID_BYTES: usize = 128;
const MAX_ARCHIVE_NAME_BYTES: usize = 256;
const MAX_LOGGED_RANGE_CHARS: usize = 96;

fn validate_prepare_archive_req(
    req: &filemanager::FmDownloadArchiveReq,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if req.medium.len() > MAX_ARCHIVE_ID_BYTES || req.medium.chars().any(char::is_control) {
        return Err(err_resp(StatusCode::BAD_REQUEST, "介质类型参数无效"));
    }
    if req.drive_id.len() > MAX_ARCHIVE_ID_BYTES || req.drive_id.chars().any(char::is_control) {
        return Err(err_resp(StatusCode::BAD_REQUEST, "网盘 ID 参数无效"));
    }
    if req.format.len() > MAX_ARCHIVE_ID_BYTES || req.format.chars().any(char::is_control) {
        return Err(err_resp(StatusCode::BAD_REQUEST, "归档格式参数无效"));
    }
    if let Some(ref name) = req.archive_name {
        if name.len() > MAX_ARCHIVE_NAME_BYTES || name.chars().any(char::is_control) {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "归档文件名长度超限或包含非法字符",
            ));
        }
    }
    if req.item_ids.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "打包下载项目列表不能为空",
        ));
    }
    if req.item_ids.len() > MAX_ARCHIVE_ITEMS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("打包下载单次最多支持 {} 个项目", MAX_ARCHIVE_ITEMS),
        ));
    }
    for id in &req.item_ids {
        if id.len() > MAX_ARCHIVE_PATH_BYTES || id.contains('\0') {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "打包下载目标路径长度超限或包含非法字符",
            ));
        }
    }
    Ok(())
}

fn sanitize_range_for_log(range_hdr: Option<&str>) -> String {
    match range_hdr {
        None => "none".to_string(),
        Some(raw) => raw
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_LOGGED_RANGE_CHARS)
            .collect(),
    }
}

pub(in crate::api::filemanager) async fn fm_prepare_archive(
    State(st): State<ApiState>,
    Extension(archive_tokens): Extension<Arc<ArchiveTokenStore>>,
    Json(req): Json<filemanager::FmDownloadArchiveReq>,
) -> ApiResult<filemanager::FmDownloadArchivePrepareResp> {
    validate_prepare_archive_req(&req)?;
    let plan = filemanager::prepare_archive_plan(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    let token = Uuid::new_v4().simple().to_string();
    let resp = filemanager::FmDownloadArchivePrepareResp {
        download_url: format!("/api/fm/download-archive/{}", token),
        token: token.clone(),
        filename: plan.filename.clone(),
        format: plan.format.code().to_string(),
        file_count: plan.file_count,
        total_bytes: plan.total_bytes,
    };
    archive_tokens.insert(token, Arc::new(plan));
    Ok(Json(resp))
}

pub(in crate::api::filemanager) async fn fm_download_archive(
    State(st): State<ApiState>,
    Extension(archive_tokens): Extension<Arc<ArchiveTokenStore>>,
    method: Method,
    headers: HeaderMap,
    AxumPath(token): AxumPath<String>,
) -> Response {
    let range_hdr = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let head_only = method == Method::HEAD;
    let (plan, permit) = match acquire_archive_download(&st, &archive_tokens, &token, head_only) {
        Ok(acquired) => acquired,
        Err(resp) => return *resp,
    };
    st.coord.emit_log(
        "DEBUG",
        "FileManagerDownload",
        format!(
            "归档下载请求: {} {} ({}, {} 个文件, range={})",
            method,
            plan.filename,
            plan.format.code(),
            plan.file_count,
            sanitize_range_for_log(range_hdr)
        ),
    );
    let Some(dl) =
        filemanager::stream_prepared_archive(st.coord, plan, range_hdr, head_only, permit)
    else {
        return archive_shutting_down_response();
    };
    build_download_stream_response(DownloadResponseParts {
        status: dl.status,
        content_type: dl.content_type,
        filename: dl.filename,
        body: dl.body,
        accept_ranges: dl.accept_ranges,
        content_range: dl.content_range,
        content_length: dl.content_length,
        accept_ranges_mode: AcceptRangesMode::BytesOrNone,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_archive_validator_enforces_limits_and_sanitizes_range_logs() {
        let empty = filemanager::FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec![],
            format: "zip".into(),
            archive_name: None,
        };
        assert_eq!(
            validate_prepare_archive_req(&empty).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        let bad_name = filemanager::FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec!["/media/a.mkv".into()],
            format: "zip".into(),
            archive_name: Some("evil\r\n.zip".into()),
        };
        assert_eq!(
            validate_prepare_archive_req(&bad_name).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        let nul_item = filemanager::FmDownloadArchiveReq {
            medium: "local".into(),
            drive_id: String::new(),
            item_ids: vec!["/media/a\0b".into()],
            format: "zip".into(),
            archive_name: None,
        };
        assert_eq!(
            validate_prepare_archive_req(&nul_item).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );

        assert_eq!(sanitize_range_for_log(None), "none");
        let long_range = format!("bytes=0-{}\r\n", "9".repeat(200));
        let sanitized = sanitize_range_for_log(Some(&long_range));
        assert_eq!(sanitized.len(), MAX_LOGGED_RANGE_CHARS);
        assert!(!sanitized.contains('\r'));
        assert!(!sanitized.contains('\n'));
    }
}
