use super::super::{bad_request_err, fm_err, internal_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::RealtimeLogEvent;
use axum::{
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::convert::Infallible;
use std::time::Duration;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

pub(super) async fn get_logs(State(st): State<ApiState>) -> ApiResult<Vec<RealtimeLogEvent>> {
    Ok(Json(st.coord.get_buffered_logs()))
}

#[derive(Serialize)]
pub(super) struct LogLevelResp {
    configured_level: String,
    effective_level: String,
    overridden: bool,
}

#[derive(Deserialize)]
pub(super) struct SetLogLevelReq {
    level: String,
}

pub(super) async fn get_log_level(State(st): State<ApiState>) -> ApiResult<LogLevelResp> {
    let (configured_level, effective_level, overridden) = st.coord.effective_log_level_info();
    Ok(Json(LogLevelResp {
        configured_level,
        effective_level,
        overridden,
    }))
}

const MAX_LOG_LEVEL_LEN: usize = 256;

pub(super) async fn set_log_level(
    State(st): State<ApiState>,
    Json(req): Json<SetLogLevelReq>,
) -> ApiResult<LogLevelResp> {
    if req.level.chars().any(char::is_control) {
        return Err(bad_request_err("日志级别参数无效或过长"));
    }
    let trimmed = req.level.trim().to_string();
    if trimmed.len() > MAX_LOG_LEVEL_LEN {
        return Err(bad_request_err("日志级别参数无效或过长"));
    }
    crate::logging::try_env_filter_from_log_level(&trimmed).map_err(bad_request_err)?;

    let level_to_save = trimmed.clone();
    let coord_for_db = st.coord.clone();
    let (_, commit_seq) = st
        .coord
        .db
        .update_config(move |cfg| {
            cfg.logging.log_level = level_to_save;
            Ok(coord_for_db.next_config_commit_seq())
        })
        .await
        .map_err(internal_err)?;
    st.coord.apply_committed_log_level(commit_seq, trimmed);

    let (configured_level, effective_level, overridden) = st.coord.effective_log_level_info();
    if !overridden {
        let eff_lower = effective_level.to_ascii_lowercase();
        if eff_lower == "debug" || eff_lower == "trace" {
            st.coord.emit_log(
                "DEBUG",
                "Logging",
                format!(
                    "已切换至 {} 调试日志模式，后续将输出同步、封面、通知与下载的详细追踪日志",
                    effective_level
                ),
            );
        } else {
            st.coord.emit_log(
                "INFO",
                "Logging",
                format!("运行日志级别已切换为 {}", effective_level),
            );
        }
    }
    Ok(Json(LogLevelResp {
        configured_level,
        effective_level,
        overridden,
    }))
}

pub(super) async fn clear_mem_logs(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    st.coord.clear_buffered_logs();
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn clear_file_logs(State(st): State<ApiState>) -> ApiResult<serde_json::Value> {
    let raw_log_dir = st.coord.logging_config().log_dir;
    let coord_bg = st.coord.clone();
    let validated_dir = filemanager::run_blocking_fs(
        &st.coord,
        filemanager::BlockingFsTier::Interactive,
        "校验日志目录",
        move || filemanager::validate_log_dir(&coord_bg, &raw_log_dir),
    )
    .await
    .map_err(fm_err)?;
    let removed = st.coord.clear_file_logs(validated_dir).await;
    st.coord.emit_log(
        "INFO",
        "LogCleanup",
        format!("已清理 {} 个磁盘历史日志文件", removed),
    );
    Ok(Json(json!({ "removed_files": removed })))
}

struct SseClientGuard;

impl SseClientGuard {
    fn new() -> Self {
        crate::metrics::inc_sse_active_clients();
        Self
    }
}

impl Drop for SseClientGuard {
    fn drop(&mut self) {
        crate::metrics::dec_sse_active_clients();
    }
}

pub(super) async fn sse_events(
    State(st): State<ApiState>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = st.coord.log_tx.subscribe();
    let mut shutdown_rx = st.shutdown_rx.clone();
    let client_guard = SseClientGuard::new();
    let stream = BroadcastStream::new(rx).filter_map(move |res| {
        let _guard = &client_guard;
        match res {
            Ok(ev) => match serde_json::to_string(&ev) {
                Ok(data) => Some(Ok(Event::default().data(data))),
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to serialize realtime log event for SSE");
                    None
                }
            },
            Err(BroadcastStreamRecvError::Lagged(skipped)) => {
                crate::metrics::record_sse_dropped_events(skipped);
                None
            }
        }
    });
    let stream = futures::StreamExt::take_until(stream, async move {
        let _ = shutdown_rx.wait_for(|&shutting_down| shutting_down).await;
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
