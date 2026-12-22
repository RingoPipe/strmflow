use super::super::{err_resp, fm_err, ApiResult, ApiState};
use super::ArchiveTokenStore;
use crate::filemanager;
use axum::{
    extract::{Extension, Path as AxumPath, Query, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

const ARCHIVE_RETRY_AFTER_SECS: u64 = 5;
const RAW_FILE_CSP: &str = "default-src 'none'; sandbox";

pub(super) fn build_attachment_disposition(filename: &str) -> HeaderValue {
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
    let encoded = utf8_percent_encode(effective_name, NON_ALPHANUMERIC).to_string();
    let value = format!(
        "attachment; filename=\"{}\"; filename*=UTF-8''{}",
        if ascii_fallback.is_empty() {
            "download.bin".to_string()
        } else {
            ascii_fallback
        },
        encoded
    );
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

pub(super) fn is_safe_raster_image_content_type(ctype: &str) -> bool {
    let media_type = ctype
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    matches!(
        media_type.as_str(),
        "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/avif"
    )
}

pub(super) async fn fm_raw_file(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmPreviewQuery>,
) -> Response {
    match filemanager::open_raw_stream(&st.coord, &q).await {
        Ok((body, ctype)) => {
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
        Err(e) => fm_err(e).into_response(),
    }
}

pub(super) async fn fm_download_file(
    State(st): State<ApiState>,
    headers: HeaderMap,
    Query(q): Query<filemanager::FmDownloadQuery>,
) -> Response {
    let range_hdr = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    match filemanager::open_download_stream(&st.coord, &q, range_hdr).await {
        Ok(dl) => {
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
            if dl.accept_ranges {
                resp.headers_mut()
                    .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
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
        Err(e) => fm_err(e).into_response(),
    }
}

pub(super) async fn fm_prepare_archive(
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

fn archive_rate_limited_response(retry_after_secs: u64) -> Response {
    let retry_after = retry_after_secs.max(1);
    let mut resp = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "error": "并发归档下载任务已达上限，请稍后重试",
            "retry_after_seconds": retry_after
        })),
    )
        .into_response();
    if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
        resp.headers_mut().insert(header::RETRY_AFTER, val);
    }
    resp
}

pub(super) async fn fm_download_archive(
    State(st): State<ApiState>,
    Extension(archive_tokens): Extension<Arc<ArchiveTokenStore>>,
    method: Method,
    headers: HeaderMap,
    AxumPath(token): AxumPath<String>,
) -> Response {
    if st.is_shutting_down() {
        return err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，暂不接受新的归档下载",
        )
        .into_response();
    }
    let range_hdr = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let head_only = method == Method::HEAD;
    let (plan, permit) = if head_only {
        let Some(plan) = archive_tokens.get(&token) else {
            return err_resp(
                StatusCode::NOT_FOUND,
                "下载链接已失效或已使用，请重新发起打包",
            )
            .into_response();
        };
        (plan, None)
    } else {
        if archive_tokens.get(&token).is_none() {
            return err_resp(
                StatusCode::NOT_FOUND,
                "下载链接已失效或已使用，请重新发起打包",
            )
            .into_response();
        }
        let Ok(permit) = Arc::clone(&st.archive_download_semaphore).try_acquire_owned() else {
            return archive_rate_limited_response(ARCHIVE_RETRY_AFTER_SECS);
        };
        let Some(plan) = archive_tokens.acquire_for_stream(&token) else {
            return err_resp(
                StatusCode::NOT_FOUND,
                "下载链接已失效或已使用，请重新发起打包",
            )
            .into_response();
        };
        (plan, Some(permit))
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
        return err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，暂不接受新的归档下载",
        )
        .into_response();
    };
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
    resp.headers_mut().insert(
        header::ACCEPT_RANGES,
        HeaderValue::from_static(if dl.accept_ranges { "bytes" } else { "none" }),
    );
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
