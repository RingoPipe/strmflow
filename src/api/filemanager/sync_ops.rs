use super::super::{fm_err, ApiResult, ApiState};
use crate::filemanager;
use axum::{extract::State, Json};

pub(super) async fn fm_sync_selected(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmSyncSelectedReq>,
) -> ApiResult<filemanager::FmSyncSelectedResp> {
    let res = filemanager::sync_selected_from_cloud(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_compare_strm(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmCompareStrmReq>,
) -> ApiResult<filemanager::FmCompareStrmResp> {
    let resp = filemanager::compare_cloud_vs_local_strm(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

pub(super) async fn fm_notify_refresh(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmNotifyRefreshReq>,
) -> ApiResult<filemanager::FmOpResult> {
    let res = filemanager::notify_refresh_paths(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_local_organize(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmLocalOrganizeReq>,
) -> ApiResult<filemanager::FmLocalOrganizeResp> {
    let resp = filemanager::organize_local_dir(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}
