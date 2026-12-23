use super::super::ArchiveTokenStore;
use super::guard::{acquire_archive_download, archive_shutting_down_response};
use super::headers::{build_download_stream_response, AcceptRangesMode, DownloadResponseParts};
use crate::api::{fm_err, ApiResult, ApiState};
use crate::filemanager;
use axum::{
    extract::{Extension, Path as AxumPath, State},
    http::{header, HeaderMap, Method},
    response::Response,
    Json,
};
use std::sync::Arc;
use uuid::Uuid;

pub(in crate::api::filemanager) async fn fm_prepare_archive(
    State(st): State<ApiState>,
    Extension(archive_tokens): Extension<Arc<ArchiveTokenStore>>,
    Json(req): Json<filemanager::FmDownloadArchiveReq>,
) -> ApiResult<filemanager::FmDownloadArchivePrepareResp> {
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
            range_hdr.unwrap_or("none")
        ),
    );
    let Some(dl) =
        filemanager::stream_prepared_archive(st.coord.clone(), plan, range_hdr, head_only, permit)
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
