use super::super::{bad_request_err, internal_err, ApiResult, ApiState};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::Deserialize;

#[derive(Deserialize, Default)]
pub(super) struct UpdateStatusQuery {
    #[serde(default)]
    channel: Option<String>,
}

pub(super) async fn get_system_update_status(
    State(st): State<ApiState>,
    Query(q): Query<UpdateStatusQuery>,
) -> ApiResult<crate::updater::UpdateStatusSnapshot> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let channel = q
        .channel
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let snap = st.coord.updater.status_snapshot(&cfg, channel).await;
    Ok(Json(snap))
}

#[derive(Deserialize, Default)]
pub(super) struct UpdateCheckReq {
    #[serde(default)]
    channel: Option<String>,
}

pub(super) async fn check_system_update(
    State(st): State<ApiState>,
    body: Option<Json<UpdateCheckReq>>,
) -> ApiResult<crate::updater::UpdateStatusSnapshot> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let channel = body
        .as_ref()
        .and_then(|b| b.channel.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let snap = st
        .coord
        .updater
        .check_for_updates(&cfg, channel)
        .await
        .map_err(internal_err)?;
    if let Some(ref latest) = snap.latest {
        st.coord.emit_log(
            "INFO",
            "SystemUpdate",
            format!(
                "更新检测完成（通道 {}）：当前 v{}，远端 {}（{}）",
                snap.effective_channel,
                snap.current_version,
                latest.latest_version,
                if latest.has_update {
                    "有新版本"
                } else {
                    "已是最新"
                }
            ),
        );
    }
    Ok(Json(snap))
}

#[derive(Deserialize, Default)]
pub(super) struct UpdateApplyReq {
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    allow_channel_switch: bool,
    #[serde(default)]
    force_while_busy: bool,
}

pub(super) async fn apply_system_update(
    State(st): State<ApiState>,
    body: Option<Json<UpdateApplyReq>>,
) -> ApiResult<crate::updater::UpdateApplyResult> {
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let channel = req
        .channel
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let has_active_jobs = st.coord.has_active_work();
    let coord_shutdown = st.coord.clone();
    let res = st
        .coord
        .updater
        .apply_update(
            &cfg,
            channel,
            req.allow_channel_switch,
            req.force_while_busy,
            has_active_jobs,
            move || coord_shutdown.request_update_restart(),
        )
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "SystemUpdate",
        format!("触发系统更新 ({})：{}", res.target_version, res.message),
    );
    Ok(Json(res))
}
