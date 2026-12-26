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
const MAX_FM_PATH_BYTES: usize = 4096;
const MAX_FM_ID_BYTES: usize = 128;
const MAX_FM_NAME_BYTES: usize = 512;
const MAX_FM_SEARCH_QUERY_BYTES: usize = 512;
const MAX_FM_SEARCH_LIMIT: usize = 300;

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

fn validate_bounded_text(
    value: &str,
    max_bytes: usize,
    reject_all_control: bool,
    field_name: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    validate_no_nul(value, field_name)?;
    if value.len() > max_bytes || (reject_all_control && value.chars().any(char::is_control)) {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{}长度超限或包含非法字符", field_name),
        ));
    }
    Ok(())
}

fn validate_item_ids(
    item_ids: &[String],
    field_name: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    for id in item_ids {
        validate_bounded_text(id, MAX_FM_PATH_BYTES, false, field_name)?;
    }
    Ok(())
}

pub(super) async fn fm_list_dir(
    State(st): State<ApiState>,
    Query(q): Query<filemanager::FmListQuery>,
) -> ApiResult<filemanager::FmListResp> {
    validate_bounded_text(&q.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&q.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    validate_bounded_text(&q.path, MAX_FM_PATH_BYTES, false, "目录路径")?;
    validate_bounded_text(&q.folder_id, MAX_FM_PATH_BYTES, true, "目录 ID")?;
    let resp = filemanager::list_directory(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

pub(super) async fn fm_search(
    State(st): State<ApiState>,
    Query(mut q): Query<filemanager::FmSearchQuery>,
) -> ApiResult<filemanager::FmSearchResp> {
    validate_bounded_text(&q.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&q.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    validate_bounded_text(&q.root_path, MAX_FM_PATH_BYTES, false, "搜索根目录")?;
    validate_bounded_text(&q.q, MAX_FM_SEARCH_QUERY_BYTES, true, "搜索关键词")?;
    validate_bounded_text(&q.kind, MAX_FM_ID_BYTES, true, "搜索类型")?;
    q.limit = q.limit.clamp(1, MAX_FM_SEARCH_LIMIT);
    let resp = filemanager::search_files(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

pub(super) async fn fm_mkdir(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmMkdirReq>,
) -> ApiResult<filemanager::FmEntry> {
    validate_bounded_text(&req.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&req.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    validate_bounded_text(&req.name, MAX_FM_NAME_BYTES, true, "目录名称")?;
    validate_bounded_text(&req.parent_path, MAX_FM_PATH_BYTES, false, "父目录路径")?;
    let entry = filemanager::mkdir(&st.coord, &req).await.map_err(fm_err)?;
    Ok(Json(entry))
}

pub(super) async fn fm_rename(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmRenameReq>,
) -> ApiResult<serde_json::Value> {
    validate_bounded_text(&req.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&req.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    validate_bounded_text(&req.item_id, MAX_FM_PATH_BYTES, false, "目标路径")?;
    validate_bounded_text(&req.new_name, MAX_FM_NAME_BYTES, true, "新名称")?;
    filemanager::rename_item(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn fm_batch_rename_preview(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenamePreviewReq>,
) -> ApiResult<Vec<filemanager::FmBatchRenamePreviewRow>> {
    validate_bounded_text(&req.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&req.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    if req.items.len() > MAX_BATCH_ITEMS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("批量重命名预览单次最多支持 {} 个项目", MAX_BATCH_ITEMS),
        ));
    }
    for item in &req.items {
        validate_bounded_text(&item.id, MAX_FM_PATH_BYTES, false, "目标路径")?;
        validate_bounded_text(&item.name, MAX_FM_NAME_BYTES, true, "原名称")?;
        validate_bounded_text(&item.parent_id, MAX_FM_PATH_BYTES, false, "父目录 ID")?;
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
    validate_bounded_text(&req.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&req.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    validate_batch_len(req.items.len(), "批量重命名")?;
    for item in &req.items {
        validate_bounded_text(&item.id, MAX_FM_PATH_BYTES, false, "目标路径")?;
        validate_bounded_text(&item.old_name, MAX_FM_NAME_BYTES, true, "原名称")?;
        validate_bounded_text(&item.new_name, MAX_FM_NAME_BYTES, true, "新名称")?;
    }
    let res = filemanager::execute_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_delete(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmDeleteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    validate_bounded_text(&req.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&req.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    validate_batch_len(req.item_ids.len(), "删除")?;
    validate_item_ids(&req.item_ids, "删除目标")?;
    let res = filemanager::delete_items(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

fn validate_transfer_req(
    req: &filemanager::FmTransferReq,
    op_name: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    validate_bounded_text(&req.src_medium, MAX_FM_ID_BYTES, true, "源介质类型")?;
    validate_bounded_text(&req.src_drive_id, MAX_FM_ID_BYTES, true, "源网盘 ID")?;
    validate_bounded_text(&req.dst_medium, MAX_FM_ID_BYTES, true, "目标介质类型")?;
    validate_bounded_text(&req.dst_drive_id, MAX_FM_ID_BYTES, true, "目标网盘 ID")?;
    validate_bounded_text(&req.dst_path, MAX_FM_PATH_BYTES, false, "目标路径")?;
    validate_bounded_text(&req.dst_folder_id, MAX_FM_PATH_BYTES, true, "目标目录 ID")?;
    validate_batch_len(req.item_ids.len(), op_name)?;
    validate_item_ids(&req.item_ids, "目标项目")?;
    Ok(())
}

pub(super) async fn fm_copy(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmTransferReq>,
) -> ApiResult<filemanager::FmOpResult> {
    validate_transfer_req(&req, "复制")?;
    let res = filemanager::transfer_items(&st.coord, &req, false)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_move_inspect(
    State(st): State<ApiState>,
    Json(req): Json<crate::engine::media_migrate::FmMoveInspectReq>,
) -> ApiResult<crate::engine::media_migrate::FmMoveInspectResp> {
    if req.item_ids.len() > MAX_BATCH_ITEMS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("移动预检单次最多支持 {} 个项目", MAX_BATCH_ITEMS),
        ));
    }
    validate_bounded_text(&req.src_drive_id, MAX_FM_ID_BYTES, true, "源网盘 ID")?;
    validate_bounded_text(&req.dst_drive_id, MAX_FM_ID_BYTES, true, "目标网盘 ID")?;
    validate_bounded_text(&req.dst_folder_id, MAX_FM_PATH_BYTES, true, "目标目录 ID")?;
    validate_bounded_text(&req.dst_path, MAX_FM_PATH_BYTES, false, "目标路径")?;
    validate_bounded_text(
        &req.custom_src_local_dir,
        MAX_FM_PATH_BYTES,
        false,
        "自定义源本地目录",
    )?;
    validate_bounded_text(
        &req.custom_dst_local_dir,
        MAX_FM_PATH_BYTES,
        false,
        "自定义目标本地目录",
    )?;
    validate_item_ids(&req.item_ids, "移动预检项目")?;
    let res = crate::engine::media_migrate::inspect_fm_move_migration(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_move(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmMoveApiReq>,
) -> ApiResult<filemanager::FmMoveApiResp> {
    validate_transfer_req(&req.transfer, "移动")?;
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
    validate_bounded_text(&q.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&q.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    validate_bounded_text(&q.item_id, MAX_FM_PATH_BYTES, false, "文件路径")?;
    let resp = filemanager::preview_file(&st.coord, &q)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

pub(super) async fn fm_save_content(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmSaveContentReq>,
) -> ApiResult<serde_json::Value> {
    validate_bounded_text(&req.medium, MAX_FM_ID_BYTES, true, "介质类型")?;
    validate_bounded_text(&req.drive_id, MAX_FM_ID_BYTES, true, "网盘 ID")?;
    validate_bounded_text(&req.item_id, MAX_FM_PATH_BYTES, false, "文件路径")?;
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

    #[test]
    fn bounded_text_and_item_id_validators_reject_control_chars_and_oversized_values() {
        assert_eq!(
            validate_bounded_text("bad\nname", MAX_FM_NAME_BYTES, true, "名称")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_bounded_text(
                &"x".repeat(MAX_FM_PATH_BYTES + 1),
                MAX_FM_PATH_BYTES,
                false,
                "路径"
            )
            .unwrap_err()
            .0,
            StatusCode::BAD_REQUEST
        );
        assert!(
            validate_bounded_text("/media/Movies/Show.mkv", MAX_FM_PATH_BYTES, false, "路径")
                .is_ok()
        );
        assert_eq!(
            validate_item_ids(&["ok".into(), "bad\0id".into()], "目标")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
    }
}
