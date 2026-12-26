use super::super::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use axum::{
    body::Bytes,
    extract::{Query, State},
    http::StatusCode,
    Json,
};
use serde::{de::DeserializeOwned, Deserialize};

const MAX_UPDATE_BODY_BYTES: usize = 16 * 1024;

fn parse_optional_update_channel(
    raw: Option<&str>,
) -> Result<Option<&str>, (StatusCode, Json<serde_json::Value>)> {
    let Some(channel) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if channel.eq_ignore_ascii_case("auto")
        || channel.eq_ignore_ascii_case("stable")
        || channel.eq_ignore_ascii_case("dev")
    {
        Ok(Some(channel))
    } else {
        Err(bad_request_err("更新通道无效，仅支持 auto、stable 或 dev"))
    }
}

fn parse_optional_json_body<T>(body: Bytes) -> Result<T, (StatusCode, Json<serde_json::Value>)>
where
    T: DeserializeOwned + Default,
{
    if body.len() > MAX_UPDATE_BODY_BYTES {
        return Err(err_resp(StatusCode::PAYLOAD_TOO_LARGE, "更新请求体过大"));
    }
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(T::default());
    }
    serde_json::from_slice(&body)
        .map_err(|err| bad_request_err(format!("请求 JSON 格式无效: {err}")))
}

#[derive(Deserialize, Default)]
pub(super) struct UpdateStatusQuery {
    #[serde(default)]
    channel: Option<String>,
}

pub(super) async fn get_system_update_status(
    State(st): State<ApiState>,
    Query(q): Query<UpdateStatusQuery>,
) -> ApiResult<crate::updater::UpdateStatusSnapshot> {
    let channel = parse_optional_update_channel(q.channel.as_deref())?;
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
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
    body: Bytes,
) -> ApiResult<crate::updater::UpdateStatusSnapshot> {
    let req: UpdateCheckReq = parse_optional_json_body(body)?;
    let channel = parse_optional_update_channel(req.channel.as_deref())?;
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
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
    body: Bytes,
) -> ApiResult<crate::updater::UpdateApplyResult> {
    let req: UpdateApplyReq = parse_optional_json_body(body)?;
    let channel = parse_optional_update_channel(req.channel.as_deref())?;
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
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
