use super::{err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::FileManagerRoot;
use axum::{
    extract::{Extension, Path as AxumPath, Query, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use parking_lot::Mutex;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const DEFAULT_ARCHIVE_TOKEN_TTL: Duration = Duration::from_secs(1800);
pub const DEFAULT_ARCHIVE_TOKEN_CAPACITY: usize = 256;
const ARCHIVE_RETRY_AFTER_SECS: u64 = 5;

struct PendingArchiveToken {
    plan: Arc<filemanager::PreparedArchivePlan>,
    expires_at: Instant,
    seq: u64,
}

struct ArchiveTokenStoreInner {
    entries: HashMap<String, PendingArchiveToken>,
    next_seq: u64,
}

pub struct ArchiveTokenStore {
    ttl: Duration,
    capacity: usize,
    inner: Mutex<ArchiveTokenStoreInner>,
}

impl ArchiveTokenStore {
    pub fn new(ttl: Duration, capacity: usize) -> Self {
        Self {
            ttl,
            capacity: capacity.max(1),
            inner: Mutex::new(ArchiveTokenStoreInner {
                entries: HashMap::new(),
                next_seq: 0,
            }),
        }
    }

    pub fn insert(&self, token: String, plan: Arc<filemanager::PreparedArchivePlan>) {
        self.insert_at(token, plan, Instant::now());
    }

    pub fn get(&self, token: &str) -> Option<Arc<filemanager::PreparedArchivePlan>> {
        self.get_at(token, Instant::now())
    }

    pub fn acquire_for_stream(&self, token: &str) -> Option<Arc<filemanager::PreparedArchivePlan>> {
        self.acquire_for_stream_at(token, Instant::now())
    }

    fn insert_at(&self, token: String, plan: Arc<filemanager::PreparedArchivePlan>, now: Instant) {
        let mut inner = self.inner.lock();
        inner.entries.retain(|_, v| v.expires_at > now);
        while !inner.entries.contains_key(&token) && inner.entries.len() >= self.capacity {
            let Some(oldest_key) = inner
                .entries
                .iter()
                .min_by_key(|(_, v)| (v.expires_at, v.seq))
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            inner.entries.remove(&oldest_key);
        }
        let seq = inner.next_seq;
        inner.next_seq = inner.next_seq.wrapping_add(1);
        inner.entries.insert(
            token,
            PendingArchiveToken {
                plan,
                expires_at: now + self.ttl,
                seq,
            },
        );
    }

    fn get_at(&self, token: &str, now: Instant) -> Option<Arc<filemanager::PreparedArchivePlan>> {
        let mut inner = self.inner.lock();
        inner.entries.retain(|_, v| v.expires_at > now);
        inner.entries.get(token).map(|p| Arc::clone(&p.plan))
    }

    fn acquire_for_stream_at(
        &self,
        token: &str,
        now: Instant,
    ) -> Option<Arc<filemanager::PreparedArchivePlan>> {
        let mut inner = self.inner.lock();
        inner.entries.retain(|_, v| v.expires_at > now);
        let reusable = inner
            .entries
            .get(token)
            .map(|p| p.plan.format == filemanager::FmArchiveFormat::Tar)?;
        if reusable {
            inner.entries.get(token).map(|p| Arc::clone(&p.plan))
        } else {
            inner.entries.remove(token).map(|p| p.plan)
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner.lock().entries.len()
    }
}

fn build_attachment_disposition(filename: &str) -> HeaderValue {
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

pub(super) fn router(archive_tokens: Arc<ArchiveTokenStore>) -> Router<ApiState> {
    Router::new()
        .route("/fm/media", get(fm_list_media))
        .route("/fm/roots", post(fm_add_root))
        .route("/fm/roots/init", post(fm_init_root))
        .route("/fm/roots/:id", delete(fm_delete_root))
        .route("/fm/list", get(fm_list_dir))
        .route("/fm/search", get(fm_search))
        .route("/fm/mkdir", post(fm_mkdir))
        .route("/fm/rename", post(fm_rename))
        .route("/fm/batch-rename/preview", post(fm_batch_rename_preview))
        .route("/fm/batch-rename/execute", post(fm_batch_rename_execute))
        .route("/fm/delete", post(fm_delete))
        .route("/fm/copy", post(fm_copy))
        .route("/fm/move", post(fm_move))
        .route("/fm/preview", get(fm_preview))
        .route("/fm/file-content", put(fm_save_content))
        .route("/fm/raw", get(fm_raw_file))
        .route("/fm/download", get(fm_download_file))
        .route("/fm/download-archive/prepare", post(fm_prepare_archive))
        .route("/fm/download-archive/:token", get(fm_download_archive))
        .route("/fm/sync", post(fm_sync_selected))
        .route("/fm/generate-strm", post(fm_sync_selected))
        .route("/fm/compare-strm", post(fm_compare_strm))
        .route("/fm/notify-refresh", post(fm_notify_refresh))
        .route("/fm/local-organize", post(fm_local_organize))
        .layer(Extension(archive_tokens))
}

async fn fm_list_media(State(st): State<ApiState>) -> ApiResult<Vec<filemanager::FmStorageMedium>> {
    let list = filemanager::list_storage_media(&st.coord)
        .await
        .map_err(|e| {
            let msg = e.to_string();
            if filemanager::is_blocking_fs_timeout_error(&msg)
                || filemanager::is_blocking_fs_unavailable_error(&msg)
            {
                fm_err(e)
            } else {
                internal_err(e)
            }
        })?;
    Ok(Json(list))
}

async fn fm_add_root(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmAddRootReq>,
) -> ApiResult<FileManagerRoot> {
    let raw_path = req.path.trim().to_string();
    if raw_path.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "目录路径不能为空"));
    }
    let coord = st.coord.clone();
    let canon = filemanager::run_blocking_fs(
        &st.coord,
        filemanager::BlockingFsTier::Interactive,
        "校验本地根目录",
        move || filemanager::validate_configured_local_root(&coord, &raw_path, true),
    )
    .await
    .map_err(fm_err)?;

    let norm_path = filemanager::path_to_display_slash(&canon);
    let label = if req.name.trim().is_empty() {
        canon
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| norm_path.clone())
    } else {
        req.name.trim().to_string()
    };

    let (_, added) = st
        .coord
        .db
        .update_config_if_changed(move |cfg| {
            if cfg.file_manager_roots.iter().any(|r| {
                filemanager::strip_windows_verbatim_prefix_str(&r.path).replace('\\', "/")
                    == norm_path
            }) {
                return Ok((false, None));
            }
            let item = FileManagerRoot {
                id: format!("fmroot-{}", Uuid::new_v4().simple()),
                name: label,
                path: norm_path,
            };
            cfg.file_manager_roots.push(item.clone());
            Ok((true, Some(item)))
        })
        .await
        .map_err(internal_err)?;
    let Some(item) = added else {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "该目录已存在于收藏根目录中",
        ));
    };
    Ok(Json(item))
}

async fn fm_init_root(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmInitRootReq>,
) -> ApiResult<serde_json::Value> {
    let created_path = filemanager::init_local_root(&st.coord, &req.path)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true, "path": created_path })))
}

async fn fm_delete_root(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .db
        .update_config_if_changed(move |cfg| {
            let before = cfg.file_manager_roots.len();
            cfg.file_manager_roots.retain(|r| r.id != id);
            Ok((cfg.file_manager_roots.len() != before, ()))
        })
        .await
        .map_err(internal_err)?;
    Ok(Json(json!({ "ok": true })))
}

async fn fm_list_dir(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmListQuery>,
) -> ApiResult<filemanager::FmListResp> {
    let resp = filemanager::list_directory(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

async fn fm_search(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmSearchQuery>,
) -> ApiResult<filemanager::FmSearchResp> {
    let resp = filemanager::search_files(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

async fn fm_mkdir(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmMkdirReq>,
) -> ApiResult<filemanager::FmEntry> {
    let entry = filemanager::mkdir(&st.coord, &req).await.map_err(fm_err)?;
    Ok(Json(entry))
}

async fn fm_rename(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmRenameReq>,
) -> ApiResult<serde_json::Value> {
    filemanager::rename_item(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}

async fn fm_batch_rename_preview(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenamePreviewReq>,
) -> ApiResult<Vec<filemanager::FmBatchRenamePreviewRow>> {
    let rows = filemanager::preview_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(rows))
}

async fn fm_batch_rename_execute(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenameExecuteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::execute_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_delete(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmDeleteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::delete_items(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_copy(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmTransferReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::transfer_items(&st.coord, &req, false)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_move(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmTransferReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::transfer_items(&st.coord, &req, true)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_preview(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmPreviewQuery>,
) -> ApiResult<filemanager::FmPreviewResp> {
    let resp = filemanager::preview_file(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

async fn fm_save_content(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmSaveContentReq>,
) -> ApiResult<serde_json::Value> {
    filemanager::save_file_content(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}

const RAW_FILE_CSP: &str = "default-src 'none'; sandbox";

fn is_safe_raster_image_content_type(ctype: &str) -> bool {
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

async fn fm_raw_file(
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

async fn fm_download_file(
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

async fn fm_prepare_archive(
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

async fn fm_download_archive(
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

async fn fm_sync_selected(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmSyncSelectedReq>,
) -> ApiResult<filemanager::FmSyncSelectedResp> {
    let res = filemanager::sync_selected_from_cloud(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_compare_strm(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmCompareStrmReq>,
) -> ApiResult<filemanager::FmCompareStrmResp> {
    let resp = filemanager::compare_cloud_vs_local_strm(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

async fn fm_notify_refresh(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmNotifyRefreshReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::notify_refresh_paths(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

async fn fm_local_organize(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmLocalOrganizeReq>,
) -> ApiResult<filemanager::FmLocalOrganizeResp> {
    let resp = filemanager::organize_local_dir(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "tests/filemanager/mod.rs"]
mod tests;
