use crate::api::{err_resp, internal_err, ApiResult, ApiState};
use crate::models::WorkflowDefinition;
use axum::{http::StatusCode, Json};
use serde_json::json;

pub(in crate::api::workflows) fn spawn_async_webhook_workflow(
    st: &ApiState,
    wf: WorkflowDefinition,
    entry_nodes: Vec<String>,
    payload: serde_json::Value,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> ApiResult<serde_json::Value> {
    let coord = st.coord.clone();
    let shutdown_rx = st.shutdown_rx.clone();
    let spawned = st.spawn_background_task(async move {
        let _permit = permit;
        if *shutdown_rx.borrow() || coord.is_shutting_down() {
            return;
        }
        if let Err(err) =
            crate::workflow::execute_workflow(&coord, &wf, "WebhookAPI", entry_nodes, payload).await
        {
            let msg = err.to_string();
            let is_expected_skip = coord.is_shutting_down()
                || msg.contains("正在运行中，已跳过重复触发")
                || msg.contains("服务正在关闭");
            if is_expected_skip {
                tracing::debug!(
                    workflow_id = %wf.id,
                    workflow_name = %wf.name,
                    error = %err,
                    "Skipping expected async webhook workflow rejection"
                );
            } else {
                tracing::error!(
                    workflow_id = %wf.id,
                    workflow_name = %wf.name,
                    error = %err,
                    "Async webhook workflow execution failed"
                );
                coord.emit_log(
                    "ERROR",
                    "Workflow",
                    format!("工作流 '{}' (WebhookAPI) 后台执行失败：{}", wf.name, err),
                );
            }
        }
    });
    if !spawned {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    Ok(Json(json!({ "accepted": true, "mode": "async" })))
}

pub(in crate::api::workflows) async fn run_sync_webhook_workflow(
    st: &ApiState,
    wf: WorkflowDefinition,
    entry_nodes: Vec<String>,
    payload: serde_json::Value,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> ApiResult<serde_json::Value> {
    // Spawn detached so client/proxy disconnect never aborts an active workflow run.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let coord = st.coord.clone();
    let shutdown_rx = st.shutdown_rx.clone();
    let spawned = st.spawn_background_task(async move {
        let _permit = permit;
        if *shutdown_rx.borrow() || coord.is_shutting_down() {
            let _ = tx.send(Err(anyhow::anyhow!("服务正在关闭")));
            return;
        }
        let res =
            crate::workflow::execute_workflow(&coord, &wf, "WebhookAPI", entry_nodes, payload)
                .await;
        drop(_permit);
        let _ = tx.send(res);
    });
    if !spawned {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let rec = rx
        .await
        .map_err(|_| err_resp(StatusCode::INTERNAL_SERVER_ERROR, "工作流后台任务异常中断"))?
        .map_err(|err| {
            let msg = err.to_string();
            if st.is_shutting_down() || msg.contains("服务正在关闭") {
                err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭")
            } else if msg.contains("正在运行中") {
                err_resp(StatusCode::CONFLICT, msg)
            } else {
                internal_err(err)
            }
        })?;
    Ok(Json(serde_json::to_value(rec).map_err(internal_err)?))
}
