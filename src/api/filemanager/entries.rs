use super::super::{fm_err, ApiResult, ApiState};
use crate::filemanager;
use axum::{
    extract::{Query, State},
    Json,
};
use serde_json::json;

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
    let entry = filemanager::mkdir(&st.coord, &req).await.map_err(fm_err)?;
    Ok(Json(entry))
}

pub(super) async fn fm_rename(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmRenameReq>,
) -> ApiResult<serde_json::Value> {
    filemanager::rename_item(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn fm_batch_rename_preview(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenamePreviewReq>,
) -> ApiResult<Vec<filemanager::FmBatchRenamePreviewRow>> {
    let rows = filemanager::preview_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(rows))
}

pub(super) async fn fm_batch_rename_execute(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmBatchRenameExecuteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::execute_batch_rename(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_delete(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmDeleteReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::delete_items(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_copy(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmTransferReq>,
) -> ApiResult<filemanager::FmOpResult> {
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
    filemanager::save_file_content(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(json!({ "ok": true })))
}
