use super::dto::ManualWorkflowRunReq;
use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::{constant_time_eq, WorkflowDefinition, WorkflowRunRecord};
use axum::{
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::Utc;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

pub(super) type ApiErr = (StatusCode, Json<serde_json::Value>);

pub(super) fn prepare_new_workflow(wf: &mut WorkflowDefinition) -> Result<(), ApiErr> {
    if wf.id.trim().is_empty() {
        wf.id = format!("wf-{}", &Uuid::new_v4().simple().to_string()[..10]);
    }
    if wf.webhook_token.trim().is_empty() {
        wf.webhook_token = Uuid::new_v4().simple().to_string();
    }
    wf.name = wf.name.trim().to_string();
    if wf.name.is_empty() {
        wf.name = "未命名工作流".to_string();
    }
    crate::workflow::validate_workflow_dag(wf).map_err(bad_request_err)?;
    let now = Utc::now();
    wf.created_at = now;
    wf.updated_at = now;
    Ok(())
}

pub(super) fn normalize_and_validate_workflow_update(
    id: &str,
    wf: &mut WorkflowDefinition,
) -> Result<(), ApiErr> {
    wf.id = id.to_string();
    wf.name = wf.name.trim().to_string();
    if wf.name.is_empty() {
        wf.name = "未命名工作流".to_string();
    }
    crate::workflow::validate_workflow_dag(wf).map_err(bad_request_err)
}

pub(super) fn verify_workflow_webhook_token(
    wf: &WorkflowDefinition,
    query_token: &str,
    headers: &HeaderMap,
) -> Result<(), ApiErr> {
    let hdr_tok = headers
        .get("x-workflow-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let provided = if !query_token.trim().is_empty() {
        query_token.trim()
    } else {
        hdr_tok
    };
    let expected = wf.webhook_token.trim();
    if expected.is_empty() || !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "无效的工作流 Webhook Token",
        ));
    }
    Ok(())
}

pub(super) fn webhook_entry_node_ids(wf: &WorkflowDefinition) -> Vec<String> {
    wf.nodes
        .iter()
        .filter(|n| n.kind == "trigger_webhook")
        .map(|n| n.id.clone())
        .collect()
}

pub(super) fn acquire_workflow_concurrency_permit(
    st: &ApiState,
) -> Result<tokio::sync::OwnedSemaphorePermit, ApiErr> {
    Arc::clone(&st.workflow_webhook_semaphore)
        .try_acquire_owned()
        .map_err(|_| {
            err_resp(
                StatusCode::TOO_MANY_REQUESTS,
                "并发运行的工作流数量过多，请稍后再试",
            )
        })
}

pub(super) async fn spawn_async_manual_workflow(
    st: &ApiState,
    wf: WorkflowDefinition,
    req: ManualWorkflowRunReq,
    run_id: String,
    permit: tokio::sync::OwnedSemaphorePermit,
    wf_guard: crate::engine::WorkflowRunGuard,
) -> ApiResult<WorkflowRunRecord> {
    let now = Utc::now();
    let initial_record = WorkflowRunRecord {
        id: run_id.clone(),
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        trigger_source: "ManualRun".to_string(),
        status: "running".to_string(),
        started_at: now,
        duration_ms: 0,
        summary: "工作流已在后台启动，关闭页面也不会中断".to_string(),
        node_runs: Vec::new(),
    };
    let persisted = st
        .coord
        .db
        .checkpoint_workflow_run(&initial_record, true)
        .await
        .map_err(internal_err)?;
    if !persisted {
        return Err(err_resp(StatusCode::NOT_FOUND, "工作流不存在"));
    }

    let coord = st.coord.clone();
    let shutdown_rx = st.shutdown_rx.clone();
    let wf_bg = wf.clone();
    let entry_ids = req.entry_node_ids;
    let payload = req.payload;
    let run_id_bg = run_id.clone();
    let spawned = st.spawn_background_task(async move {
        let _permit = permit;
        if *shutdown_rx.borrow() || coord.is_shutting_down() {
            drop(wf_guard);
            crate::workflow::cancel_prepersisted_run_record(
                &coord,
                &wf_bg,
                run_id_bg,
                "ManualRun",
                now,
            )
            .await;
            return;
        }
        if let Err(err) = crate::workflow::execute_reserved_workflow_with_started_at(
            &coord,
            &wf_bg,
            "ManualRun",
            entry_ids,
            payload,
            crate::workflow::ReservedWorkflowRun {
                run_id: run_id_bg.clone(),
                started_at: now,
                wf_guard,
            },
        )
        .await
        {
            let msg = err.to_string();
            if coord.is_shutting_down() || msg.contains("服务正在关闭") {
                crate::workflow::cancel_prepersisted_run_record(
                    &coord,
                    &wf_bg,
                    run_id_bg,
                    "ManualRun",
                    now,
                )
                .await;
            } else {
                crate::workflow::fail_prepersisted_run_record(
                    &coord,
                    &wf_bg,
                    run_id_bg,
                    "ManualRun",
                    now,
                    &msg,
                )
                .await;
                coord.emit_log(
                    "ERROR",
                    "Workflow",
                    format!("工作流 '{}' 后台执行失败: {}", wf_bg.name, err),
                );
            }
        }
    });
    if !spawned {
        let _ = st.coord.db.delete_workflow_run(&run_id).await;
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    Ok(Json(initial_record))
}

pub(super) async fn run_sync_manual_workflow(
    st: &ApiState,
    wf: WorkflowDefinition,
    req: ManualWorkflowRunReq,
    run_id: String,
    permit: tokio::sync::OwnedSemaphorePermit,
    wf_guard: crate::engine::WorkflowRunGuard,
) -> ApiResult<WorkflowRunRecord> {
    // Spawn detached from the HTTP request future so reverse-proxy timeouts (e.g. Nginx 60s 504)
    // or closing the browser tab never cancel an in-flight workflow mid-execution.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let coord = st.coord.clone();
    let shutdown_rx = st.shutdown_rx.clone();
    let spawned = st.spawn_background_task(async move {
        let _permit = permit;
        if *shutdown_rx.borrow() || coord.is_shutting_down() {
            drop(wf_guard);
            let _ = tx.send(Err(anyhow::anyhow!("服务正在关闭")));
            return;
        }
        let res = crate::workflow::execute_reserved_workflow(
            &coord,
            &wf,
            "ManualRun",
            req.entry_node_ids,
            req.payload,
            run_id,
            wf_guard,
        )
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
            if st.is_shutting_down() || err.to_string().contains("服务正在关闭") {
                err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭")
            } else {
                internal_err(err)
            }
        })?;
    Ok(Json(rec))
}

pub(super) fn spawn_async_webhook_workflow(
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

pub(super) async fn run_sync_webhook_workflow(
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
            if st.is_shutting_down() || err.to_string().contains("服务正在关闭") {
                err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭")
            } else {
                internal_err(err)
            }
        })?;
    Ok(Json(serde_json::to_value(rec).map_err(internal_err)?))
}
