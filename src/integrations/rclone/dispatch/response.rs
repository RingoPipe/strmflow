use super::super::super::http::{
    classify_reqwest_error, drain_and_discard, read_bounded_text, IntegrationOutcome,
    PendingMeasurement, RetrySendError, MAX_CONTROL_RESPONSE_BYTES, MAX_DRAIN_BYTES,
};
use super::super::response::inspect_rclone_json_body;
use super::request::RcloneDirRequest;

pub(super) enum DirRefreshOutcome {
    Success(String),
    Failure(String),
    CircuitOpen,
    Cancelled,
}

pub(super) async fn handle_dir_refresh_result(
    ctx: &RcloneDirRequest<'_>,
    dir: &str,
    recursive: bool,
    send_res: std::result::Result<(reqwest::Response, Option<PendingMeasurement>), RetrySendError>,
) -> DirRefreshOutcome {
    match send_res {
        Ok((r, mut pending_metric)) if r.status().is_success() => {
            let status = r.status();
            let body = match read_bounded_text(r, MAX_CONTROL_RESPONSE_BYTES).await {
                Ok(text) => text,
                Err(e) => {
                    if let Some(m) = pending_metric.take() {
                        m.record(classify_reqwest_error(&e));
                    }
                    return DirRefreshOutcome::Failure(format!(
                        "Rclone [{}] 请求异常: {}",
                        ctx.target_name, e
                    ));
                }
            };
            if let Err(detail) = inspect_rclone_json_body(&body, ctx.password) {
                if let Some(m) = pending_metric.take() {
                    m.record(IntegrationOutcome::AppError);
                }
                tracing::warn!(
                    target_name = %ctx.target_name,
                    status = status.as_u16(),
                    dir = %dir,
                    detail = %detail,
                    "Rclone refresh returned application error on HTTP 2xx"
                );
                return DirRefreshOutcome::Failure(format!(
                    "Rclone [{}] 刷新失败 dir='{}' (应用层错误)",
                    ctx.target_name, dir
                ));
            }
            if let Some(m) = pending_metric.take() {
                m.record(IntegrationOutcome::Success);
            }
            DirRefreshOutcome::Success(format!(
                "Rclone [{}] 刷新成功 dir='{}' (recursive={}, sync={})",
                ctx.target_name, dir, recursive, ctx.sync_mode
            ))
        }
        Ok((r, _)) => {
            let status = r.status();
            drain_and_discard(r, MAX_DRAIN_BYTES).await;
            DirRefreshOutcome::Failure(format!(
                "Rclone [{}] HTTP {} dir='{}'",
                ctx.target_name, status, dir
            ))
        }
        Err(RetrySendError::Transport(e)) => DirRefreshOutcome::Failure(format!(
            "Rclone [{}] 请求异常: {}",
            ctx.target_name,
            e.without_url()
        )),
        Err(RetrySendError::CircuitOpen { .. }) => DirRefreshOutcome::CircuitOpen,
        Err(RetrySendError::Cancelled) => DirRefreshOutcome::Cancelled,
    }
}
