use super::super::{err_resp, fm_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::FileManagerRoot;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde_json::json;
use uuid::Uuid;

const MAX_ROOT_PATH_BYTES: usize = 4096;
const MAX_ROOT_NAME_CHARS: usize = 128;
const MAX_ROOT_ID_BYTES: usize = 128;
const GENERIC_INTERNAL_ERR_MSG: &str = "内部服务错误，请查看服务端日志";

fn sanitized_internal_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!(error = %e, "FileManager API internal error");
    err_resp(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_INTERNAL_ERR_MSG)
}

fn validate_root_path_input(raw: &str) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "目录路径不能为空"));
    }
    if trimmed.len() > MAX_ROOT_PATH_BYTES || trimmed.chars().any(char::is_control) {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "目录路径长度超限或包含非法字符",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_root_name_input(raw: &str) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > MAX_ROOT_NAME_CHARS || trimmed.chars().any(char::is_control) {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "根目录名称长度超限或包含控制字符",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_root_id_input(raw: &str) -> Result<String, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ROOT_ID_BYTES
        || trimmed.chars().any(char::is_control)
    {
        return Err(err_resp(StatusCode::BAD_REQUEST, "根目录 ID 无效"));
    }
    Ok(trimmed.to_string())
}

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
                sanitized_internal_err(e)
            }
        })?;
    Ok(Json(list))
}

pub(super) async fn fm_add_root(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmAddRootReq>,
) -> ApiResult<FileManagerRoot> {
    let raw_path = validate_root_path_input(&req.path)?;
    let custom_name = validate_root_name_input(&req.name)?;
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
    let label = if custom_name.is_empty() {
        canon
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| norm_path.clone())
    } else {
        custom_name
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
        .map_err(sanitized_internal_err)?;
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
    let raw_path = validate_root_path_input(&req.path)?;
    let created_path = filemanager::init_local_root(&st.coord, &raw_path)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true, "path": created_path })))
}

pub(super) async fn fm_delete_root(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let clean_id = validate_root_id_input(&id)?;
    st.coord
        .db
        .update_config_if_changed(move |cfg| {
            let before = cfg.file_manager_roots.len();
            cfg.file_manager_roots.retain(|r| r.id != clean_id);
            Ok((cfg.file_manager_roots.len() != before, ()))
        })
        .await
        .map_err(sanitized_internal_err)?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_input_validators_reject_empty_nul_control_and_oversized_values() {
        assert_eq!(
            validate_root_path_input("   ").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_root_path_input("/media/a\0b").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_root_path_input(&"a".repeat(MAX_ROOT_PATH_BYTES + 1))
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_root_path_input(" /media/ok ").unwrap(),
            "/media/ok"
        );

        assert_eq!(
            validate_root_name_input(&"n".repeat(MAX_ROOT_NAME_CHARS + 1))
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_root_name_input("bad\nname").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(validate_root_name_input("  Media  ").unwrap(), "Media");

        assert_eq!(
            validate_root_id_input("  ").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_root_id_input(&"i".repeat(MAX_ROOT_ID_BYTES + 1))
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_root_id_input("bad\rid").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn sanitized_internal_err_hides_raw_error_details() {
        let (code, body) = sanitized_internal_err("sqlite secret detail: /var/lib/internal.db");
        assert_eq!(code, StatusCode::INTERNAL_SERVER_ERROR);
        let msg = body.0["error"].as_str().unwrap_or_default();
        assert_eq!(msg, GENERIC_INTERNAL_ERR_MSG);
        assert!(!msg.contains("sqlite"));
        assert!(!msg.contains("/var/lib/internal.db"));
    }
}
