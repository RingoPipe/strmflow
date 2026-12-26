use super::super::{err_resp, fm_err, ApiResult, ApiState};
use crate::filemanager;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    Json,
};
use serde_json::json;

const MAX_BATCH_ITEMS: usize = 2000;
const MAX_SAVE_CONTENT_BYTES: usize = 16 * 1024 * 1024;

fn validate_batch_len(
    len: usize,
    op_name: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if len == 0 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{}项目列表不能为空", op_name),
        ));
    }
    if len > MAX_BATCH_ITEMS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{}单次最多支持 {} 个项目", op_name, MAX_BATCH_ITEMS),
        ));
    }
    Ok(())
}

fn validate_no_nul(
    value: &str,
    field_name: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if value.contains('\0') {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{}包含非法空字符", field_name),
        ));
    }
    Ok(())
}

pub(super) async fn fm_list_dir(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmListQuery>,
) -> ApiResult<filemanager::FmListResp> {
    let resp = filemanager::list_directory(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

pub(super) async fn fm_search(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmSearchQuery>,
) -> ApiResult<filemanager::FmSearchResp> {
    let resp = filemanager::search_files(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

pub(super) async fn fm_mkdir(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmMkdirReq>,
) -> ApiResult<filemanager::FmEntry> {
    validate_no_nul(&req.name, "目录名称")?;
    validate_no_nul(&req.parent_path, "父目录路径")?;
    let entry = filemanager::mkdir(&st.coord, &req).await.map_err(fm_err)?;
    Ok(Json(entry))
}

pub(super) async fn fm_rename(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmRenameReq>,
) -> ApiResult<serde_json::Value> {
    validate_no_nul(&req.item_id, "目标路径")?;
    validate_no_nul(&req.new_name, "新名称")?;
    filemanager::rename_item(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn fm_batch_rename_preview(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenamePreviewReq>,
) -> ApiResult<Vec<filemanager::FmBatchRenamePreviewRow>> {
    if req.items.len() > MAX_BATCH_ITEMS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("批量重命名预览单次最多支持 {} 个项目", MAX_BATCH_ITEMS),
        ));
    }
    let rows = filemanager::preview_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(rows))
}

pub(super) async fn fm_batch_rename_execute(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenameExecuteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    validate_batch_len(req.items.len(), "批量重命名")?;
    let res = filemanager::execute_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_delete(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmDeleteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    validate_batch_len(req.item_ids.len(), "删除")?;
    let res = filemanager::delete_items(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_copy(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmTransferReq>,
) -> ApiResult<filemanager::FmOpResult> {
    validate_batch_len(req.item_ids.len(), "复制")?;
    let res = filemanager::transfer_items(&st.coord, &req, false)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_move_inspect(
    State(st): State<ApiState>,
    Json(req): Json<crate::engine::media_migrate::FmMoveInspectReq>,
) -> ApiResult<crate::engine::media_migrate::FmMoveInspectResp> {
    let res = crate::engine::media_migrate::inspect_fm_move_migration(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_move(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmMoveApiReq>,
) -> ApiResult<filemanager::FmMoveApiResp> {
    validate_batch_len(req.transfer.item_ids.len(), "移动")?;
    let (op, migration_summary) = filemanager::transfer_items_with_migration(
        &st.coord,
        &req.transfer,
        true,
        req.migration.as_ref(),
    )
    .await
    .map_err(fm_err)?;
    Ok(Json(filemanager::FmMoveApiResp {
        op,
        migration_summary,
    }))
}

pub(super) async fn fm_preview(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmPreviewQuery>,
) -> ApiResult<filemanager::FmPreviewResp> {
    let resp = filemanager::preview_file(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

pub(super) async fn fm_save_content(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmSaveContentReq>,
) -> ApiResult<serde_json::Value> {
    validate_no_nul(&req.item_id, "文件路径")?;
    if req.content.len() > MAX_SAVE_CONTENT_BYTES {
        return Err(err_resp(
            StatusCode::PAYLOAD_TOO_LARGE,
            "文件内容超出最大保存体积限制",
        ));
    }
    filemanager::save_file_content(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_and_nul_validators_enforce_boundaries() {
        assert_eq!(
            validate_batch_len(0, "删除").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert!(validate_batch_len(1, "删除").is_ok());
        assert!(validate_batch_len(MAX_BATCH_ITEMS, "删除").is_ok());
        assert_eq!(
            validate_batch_len(MAX_BATCH_ITEMS + 1, "删除")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_no_nul("a\0b", "名称").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert!(validate_no_nul("normal.txt", "名称").is_ok());
    }
}
