use super::super::{err_resp, fm_err, ApiResult, ApiState};
use crate::filemanager;
use axum::{extract::State, http::StatusCode, Json};

const MAX_SYNC_BATCH_ITEMS: usize = 2000;
const MAX_SYNC_PATH_BYTES: usize = 4096;
const MAX_SYNC_ID_BYTES: usize = 128;
const MAX_SYNC_URL_BYTES: usize = 2048;
const MAX_SYNC_CONCURRENCY: usize = 64;

fn validate_sync_text(
    value: &str,
    max_bytes: usize,
    reject_all_control: bool,
    field_name: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if value.contains('\0')
        || value.len() > max_bytes
        || (reject_all_control && value.chars().any(char::is_control))
    {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{}长度超限或包含非法字符", field_name),
        ));
    }
    Ok(())
}

fn validate_sync_batch(
    items: &[String],
    op_name: &str,
    allow_empty: bool,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if !allow_empty && items.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{}项目列表不能为空", op_name),
        ));
    }
    if items.len() > MAX_SYNC_BATCH_ITEMS {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            format!("{}单次最多支持 {} 个项目", op_name, MAX_SYNC_BATCH_ITEMS),
        ));
    }
    for item in items {
        validate_sync_text(item, MAX_SYNC_PATH_BYTES, false, op_name)?;
    }
    Ok(())
}

pub(super) async fn fm_sync_selected(
    State(st): State<ApiState>,
    Json(mut req): Json<filemanager::FmSyncSelectedReq>,
) -> ApiResult<filemanager::FmSyncSelectedResp> {
    validate_sync_text(&req.drive_id, MAX_SYNC_ID_BYTES, true, "网盘 ID")?;
    validate_sync_text(&req.task_id, MAX_SYNC_ID_BYTES, true, "任务 ID")?;
    validate_sync_text(&req.output_dir, MAX_SYNC_PATH_BYTES, false, "输出目录")?;
    if let Some(ref mount) = req.local_mount_root {
        validate_sync_text(mount, MAX_SYNC_PATH_BYTES, false, "本地挂载根目录")?;
    }
    if let Some(ref base_url) = req.cloud_base_url {
        validate_sync_text(base_url, MAX_SYNC_URL_BYTES, true, "云端 Base URL")?;
    }
    validate_sync_batch(&req.item_ids, "定向同步", true)?;
    if let Some(c) = req.concurrency {
        req.concurrency = Some(c.clamp(1, MAX_SYNC_CONCURRENCY));
    }
    let res = filemanager::sync_selected_from_cloud(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_compare_strm(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmCompareStrmReq>,
) -> ApiResult<filemanager::FmCompareStrmResp> {
    validate_sync_text(&req.drive_id, MAX_SYNC_ID_BYTES, true, "网盘 ID")?;
    validate_sync_text(&req.folder_id, MAX_SYNC_PATH_BYTES, true, "目录 ID")?;
    validate_sync_text(&req.task_id, MAX_SYNC_ID_BYTES, true, "任务 ID")?;
    validate_sync_text(
        &req.local_strm_dir,
        MAX_SYNC_PATH_BYTES,
        false,
        "本地 STRM 目录",
    )?;
    let resp = filemanager::compare_cloud_vs_local_strm(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

pub(super) async fn fm_notify_refresh(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmNotifyRefreshReq>,
) -> ApiResult<filemanager::FmOpResult> {
    validate_sync_text(&req.medium, MAX_SYNC_ID_BYTES, true, "介质类型")?;
    validate_sync_text(&req.drive_id, MAX_SYNC_ID_BYTES, true, "网盘 ID")?;
    validate_sync_batch(&req.paths, "刷新通知", false)?;
    let res = filemanager::notify_refresh_paths(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(res))
}

pub(super) async fn fm_local_organize(
    State(st): State<ApiState>,
    Json(req): Json<filemanager::FmLocalOrganizeReq>,
) -> ApiResult<filemanager::FmLocalOrganizeResp> {
    if req.root_path.trim().is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "整理根目录不能为空"));
    }
    validate_sync_text(&req.root_path, MAX_SYNC_PATH_BYTES, true, "整理根目录")?;
    let resp = filemanager::organize_local_dir(&st.coord, &req)
        .await
        .map_err(fm_err)?;
    Ok(Json(resp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_ops_validators_enforce_batch_and_character_bounds() {
        assert_eq!(
            validate_sync_batch(&[], "刷新通知", false).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert!(validate_sync_batch(&[], "定向同步", true).is_ok());
        let oversized: Vec<String> = (0..=MAX_SYNC_BATCH_ITEMS)
            .map(|i| format!("id-{i}"))
            .collect();
        assert_eq!(
            validate_sync_batch(&oversized, "定向同步", true)
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_sync_batch(&["bad\0path".into()], "刷新通知", false)
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_sync_text("bad\r\nurl", MAX_SYNC_URL_BYTES, true, "URL")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert!(validate_sync_batch(&["item-1".into()], "定向同步", true).is_ok());
    }
}
