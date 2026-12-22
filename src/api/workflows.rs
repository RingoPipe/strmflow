use super::config::{
    merge_preserved_workflow_node_headers, redact_workflow, redact_workflow_node_headers,
};
use super::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::*;
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
    Json, Router,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

pub(super) fn router() -> Router<ApiState> {
    Router::new()
        .route("/workflows", get(list_workflows).post(create_workflow))
        .route(
            "/workflows/:id",
            put(update_workflow).delete(delete_workflow),
        )
        .route("/workflows/:id/rotate-token", post(rotate_workflow_token))
        .route("/workflows/:id/run", post(run_workflow_manual))
        .route("/workflows/:id/runs", get(list_workflow_runs_api))
}

pub(super) fn public_router() -> Router<ApiState> {
    Router::new().route("/api/workflows/:id/trigger", post(trigger_workflow_webhook))
}

async fn list_workflows(State(st): State<ApiState>) -> ApiResult<Vec<WorkflowDefinition>> {
    let workflows = st
        .coord
        .db
        .list_workflows()
        .await
        .map_err(internal_err)?
        .into_iter()
        .map(redact_workflow)
        .collect();
    Ok(Json(workflows))
}

async fn create_workflow(
    State(st): State<ApiState>,
    Json(mut wf): Json<WorkflowDefinition>,
) -> ApiResult<WorkflowDefinition> {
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
    crate::workflow::validate_workflow_dag(&wf).map_err(bad_request_err)?;
    let now = Utc::now();
    wf.created_at = now;
    wf.updated_at = now;
    st.coord
        .db
        .upsert_workflow(&wf)
        .await
        .map_err(internal_err)?;
    st.coord
        .emit_log("INFO", "Workflow", format!("已创建工作流 '{}'", wf.name));
    redact_workflow_node_headers(&mut wf);
    Ok(Json(wf))
}

async fn update_workflow(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(mut wf): Json<WorkflowDefinition>,
) -> ApiResult<WorkflowDefinition> {
    wf.id = id.clone();
    wf.name = wf.name.trim().to_string();
    if wf.name.is_empty() {
        wf.name = "未命名工作流".to_string();
    }
    crate::workflow::validate_workflow_dag(&wf).map_err(bad_request_err)?;
    let updated = st
        .coord
        .db
        .update_workflow_atomic(&id, move |existing| {
            if wf.webhook_token.trim().is_empty() {
                wf.webhook_token = if !existing.webhook_token.trim().is_empty() {
                    existing.webhook_token.clone()
                } else {
                    Uuid::new_v4().simple().to_string()
                };
            }
            merge_preserved_workflow_node_headers(&mut wf, &existing);
            wf.created_at = existing.created_at;
            wf.last_run_at = existing.last_run_at;
            wf.last_status = existing.last_status;
            wf.updated_at = Utc::now();
            wf
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "工作流不存在"))?;
    Ok(Json(redact_workflow(updated)))
}

async fn rotate_workflow_token(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<WorkflowDefinition> {
    let mut wf = st
        .coord
        .db
        .update_workflow_atomic(&id, |mut existing| {
            existing.webhook_token = Uuid::new_v4().simple().to_string();
            existing.updated_at = Utc::now();
            existing
        })
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "工作流不存在"))?;
    st.coord.emit_log(
        "INFO",
        "Workflow",
        format!("已重置工作流 '{}' 的 Webhook 密钥", wf.name),
    );
    redact_workflow_node_headers(&mut wf);
    Ok(Json(wf))
}

async fn delete_workflow(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    st.coord
        .db
        .delete_workflow(&id)
        .await
        .map_err(internal_err)?;
    if let Some(job_id) = st.coord.find_active_job_id("workflow", &id) {
        let _ = st.coord.cancel_job(&job_id);
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
struct ManualWorkflowRunReq {
    #[serde(default)]
    pub entry_node_ids: Vec<String>,
    #[serde(default)]
    pub payload: serde_json::Value,
    #[serde(default)]
    pub r#async: bool,
}

async fn run_workflow_manual(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ManualWorkflowRunReq>>,
) -> ApiResult<WorkflowRunRecord> {
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Server is shutting down",
        ));
    }
    let wf = st
        .coord
        .db
        .get_workflow(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "工作流不存在"))?;
    let req = body.map(|b| b.0).unwrap_or_default();
    crate::workflow::validate_workflow_dag(&wf).map_err(bad_request_err)?;
    let permit = Arc::clone(&st.workflow_webhook_semaphore)
        .try_acquire_owned()
        .map_err(|_| {
            err_resp(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many concurrent workflow runs",
            )
        })?;
    let Some(wf_guard) = st.coord.try_reserve_workflow_run(&wf.id) else {
        return Err(err_resp(
            StatusCode::CONFLICT,
            format!("工作流 '{}' 正在运行中，请稍后再试", wf.name),
        ));
    };
    let run_id = Uuid::new_v4().to_string();

    if req.r#async {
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
            return Err(err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Server is shutting down",
            ));
        }
        return Ok(Json(initial_record));
    }

    // Spawn detached from the HTTP request future so reverse-proxy timeouts (e.g. Nginx 60s 504)
    // or closing the browser tab never cancel an in-flight workflow mid-execution.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let coord = st.coord.clone();
    let shutdown_rx = st.shutdown_rx.clone();
    let spawned = st.spawn_background_task(async move {
        let _permit = permit;
        if *shutdown_rx.borrow() || coord.is_shutting_down() {
            drop(wf_guard);
            let _ = tx.send(Err(anyhow::anyhow!("Server is shutting down")));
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
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Server is shutting down",
        ));
    }
    let rec = rx
        .await
        .map_err(|_| err_resp(StatusCode::INTERNAL_SERVER_ERROR, "工作流后台任务异常中断"))?
        .map_err(|err| {
            if st.is_shutting_down() || err.to_string().contains("服务正在关闭") {
                err_resp(StatusCode::SERVICE_UNAVAILABLE, "Server is shutting down")
            } else {
                internal_err(err)
            }
        })?;
    Ok(Json(rec))
}

async fn list_workflow_runs_api(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Vec<WorkflowRunRecord>> {
    Ok(Json(
        st.coord
            .db
            .list_workflow_runs(&id, 30)
            .await
            .map_err(internal_err)?,
    ))
}

#[derive(Deserialize, Default)]
struct WorkflowWebhookQuery {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub r#async: bool,
}

async fn trigger_workflow_webhook(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<WorkflowWebhookQuery>,
    headers: HeaderMap,
    raw_body: axum::body::Bytes,
) -> ApiResult<serde_json::Value> {
    if st.is_shutting_down() {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Server is shutting down",
        ));
    }
    let wf = st
        .coord
        .db
        .get_workflow(&id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "Workflow not found"))?;
    if !wf.enabled {
        return Err(err_resp(StatusCode::FORBIDDEN, "Workflow is disabled"));
    }

    let hdr_tok = headers
        .get("x-workflow-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let provided = if !q.token.trim().is_empty() {
        q.token.trim()
    } else {
        hdr_tok
    };
    let expected = wf.webhook_token.trim();
    if expected.is_empty() || !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
        return Err(err_resp(
            StatusCode::FORBIDDEN,
            "Invalid workflow webhook token",
        ));
    }

    let payload: serde_json::Value = if raw_body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&raw_body)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&raw_body) }))
    };

    let entry_nodes: Vec<String> = wf
        .nodes
        .iter()
        .filter(|n| n.kind == "trigger_webhook")
        .map(|n| n.id.clone())
        .collect();

    let permit = Arc::clone(&st.workflow_webhook_semaphore)
        .try_acquire_owned()
        .map_err(|_| {
            err_resp(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many concurrent workflow runs",
            )
        })?;

    if q.r#async {
        let coord = st.coord.clone();
        let shutdown_rx = st.shutdown_rx.clone();
        let spawned = st.spawn_background_task(async move {
            let _permit = permit;
            if *shutdown_rx.borrow() || coord.is_shutting_down() {
                return;
            }
            if let Err(err) =
                crate::workflow::execute_workflow(&coord, &wf, "WebhookAPI", entry_nodes, payload)
                    .await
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
            return Err(err_resp(
                StatusCode::SERVICE_UNAVAILABLE,
                "Server is shutting down",
            ));
        }
        return Ok(Json(json!({ "accepted": true, "mode": "async" })));
    }

    // Spawn detached so client/proxy disconnect never aborts an active workflow run.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let coord = st.coord.clone();
    let shutdown_rx = st.shutdown_rx.clone();
    let spawned = st.spawn_background_task(async move {
        let _permit = permit;
        if *shutdown_rx.borrow() || coord.is_shutting_down() {
            let _ = tx.send(Err(anyhow::anyhow!("Server is shutting down")));
            return;
        }
        let res =
            crate::workflow::execute_workflow(&coord, &wf, "WebhookAPI", entry_nodes, payload)
                .await;
        drop(_permit);
        let _ = tx.send(res);
    });
    if !spawned {
        return Err(err_resp(
            StatusCode::SERVICE_UNAVAILABLE,
            "Server is shutting down",
        ));
    }
    let rec = rx
        .await
        .map_err(|_| err_resp(StatusCode::INTERNAL_SERVER_ERROR, "工作流后台任务异常中断"))?
        .map_err(|err| {
            if st.is_shutting_down() || err.to_string().contains("服务正在关闭") {
                err_resp(StatusCode::SERVICE_UNAVAILABLE, "Server is shutting down")
            } else {
                internal_err(err)
            }
        })?;
    Ok(Json(serde_json::to_value(rec).map_err(internal_err)?))
}

#[cfg(test)]
#[path = "tests/workflows.rs"]
mod tests;
