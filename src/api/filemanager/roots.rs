use super::super::{err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::FileManagerRoot;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde_json::json;
use uuid::Uuid;

pub(super) async fn fm_list_media(
    State(st): State<ApiState>,
) -> ApiResult<Vec<filemanager::FmStorageMedium>> {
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

pub(super) async fn fm_add_root(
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

pub(super) async fn fm_init_root(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmInitRootReq>,
) -> ApiResult<serde_json::Value> {
    let created_path = filemanager::init_local_root(&st.coord, &req.path)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true, "path": created_path })))
}

pub(super) async fn fm_delete_root(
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
