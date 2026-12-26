use super::cleanup::stop_watch_channel_best_effort;
use super::WatchMutationGuard;
use crate::api::drives::{drive_internal_err, validate_drive_id};
use crate::api::{err_resp, ApiResult, ApiState};
use crate::models::DriveRecord;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};

pub(in crate::api::drives) async fn stop_drive_watch(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<DriveRecord> {
    let drive_id = validate_drive_id(&id)?;
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务正在关闭，无法停止 Push 通道",
        ));
    }
    let _watch_guard = WatchMutationGuard::try_acquire(drive_id).ok_or_else(|| {
        err_resp(
            StatusCode::CONFLICT,
            "该网盘的 Push 通道变更正在进行中，请稍后重试",
        )
    })?;
    let id_for_db = drive_id.to_string();
    let cleared_opt = st
        .coord
        .db
        .run_blocking_write(move |db| {
            let Some(outcome) = db.clear_drive_watch_channel(&id_for_db)? else {
                return Ok(None);
            };
            let acc = outcome
                .cleared_watch
                .as_ref()
                .and_then(|c| db.get_account(&c.account_id).ok().flatten());
            Ok(Some((outcome.drive, outcome.cleared_watch, acc)))
        })
        .await
        .map_err(drive_internal_err)?;

    let (drive, cleared_watch, acc_opt) =
        cleared_opt.ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "网盘不存在"))?;
    crate::engine::clear_watch_renewal_throttle(&st.coord, drive_id);
    st.coord.clear_watch_health(drive_id);
    if let (Some(cleared), Some(acc)) = (cleared_watch, acc_opt) {
        stop_watch_channel_best_effort(
            &st.coord,
            &acc,
            &drive.drive_id,
            &cleared.channel_id,
            &cleared.resource_id,
            "Failed to stop Google Drive watch channel",
        )
        .await;
    }
    Ok(Json(drive.redacted_for_api()))
}
