use super::super::{bad_request_err, err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::RealtimeLogEvent;
use axum::{
    extract::State,
    http::StatusCode,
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

pub(super) async fn set_log_level(
    State(st): State<ApiState>,
    Json(req): Json<SetLogLevelReq>,
) -> ApiResult<LogLevelResp> {
    let trimmed = req.level.trim().to_string();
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
    let sem = std::sync::Arc::clone(&st.blocking_fs_semaphore);
    let coord_bg = st.coord.clone();
    let validated_dir = match tokio::time::timeout(Duration::from_secs(12), async move {
        let fs_permit = sem
            .acquire_owned()
            .await
            .map_err(|_| err_resp(StatusCode::SERVICE_UNAVAILABLE, "文件系统并发队列已关闭"))?;
        match tokio::task::spawn_blocking(move || {
            let _permit = fs_permit;
            filemanager::validate_log_dir(&coord_bg, &raw_log_dir)
        })
        .await
        {
            Ok(Ok(dir)) => Ok(dir),
            Ok(Err(e)) => Err(fm_err(e)),
            Err(join_err) => Err(internal_err(anyhow::anyhow!(
                "日志目录校验任务异常: {}",
                join_err
            ))),
        }
    })
    .await
    {
        Ok(Ok(dir)) => dir,
        Ok(Err(err)) => return Err(err),
        Err(_) => {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "日志目录校验超时（12s，疑似挂载卡死）",
            ));
        }
    };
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
            Ok(ev) => {
                let data = serde_json::to_string(&ev).unwrap_or_default();
                Some(Ok(Event::default().data(data)))
            }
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
