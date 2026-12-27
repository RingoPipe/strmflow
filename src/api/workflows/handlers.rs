use super::dto::{parse_webhook_payload, ManualWorkflowRunReq, WorkflowWebhookQuery};
use super::orchestration::{
    acquire_workflow_concurrency_permit, normalize_and_validate_workflow_update,
    prepare_new_workflow, run_sync_manual_workflow, run_sync_webhook_workflow,
    spawn_async_manual_workflow, spawn_async_webhook_workflow, verify_workflow_webhook_token,
    webhook_entry_node_ids,
};
use crate::api::config::{
    merge_preserved_workflow_node_headers, redact_workflow, redact_workflow_node_headers,
};
use crate::api::{bad_request_err, err_resp, internal_err, ApiResult, ApiState};
use crate::models::{WorkflowDefinition, WorkflowRunRecord};
use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

pub(super) async fn list_workflows(
    State(st): State<ApiState>,
) -> ApiResult<Vec<WorkflowDefinition>> {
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

pub(super) async fn create_workflow(
    State(st): State<ApiState>,
    Json(mut wf): Json<WorkflowDefinition>,
) -> ApiResult<WorkflowDefinition> {
    prepare_new_workflow(&mut wf)?;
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

pub(super) async fn update_workflow(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Json(mut wf): Json<WorkflowDefinition>,
) -> ApiResult<WorkflowDefinition> {
    let id = id.trim().to_string();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "工作流 ID 不能为空"));
    }
    normalize_and_validate_workflow_update(&id, &mut wf)?;
    let updated = st
        .coord
        .db
        .update_workflow_atomic(&id, move |existing| {
            merge_preserved_workflow_node_headers(&mut wf, &existing);
            let trimmed_tok = wf.webhook_token.trim();
            if trimmed_tok.is_empty() {
                wf.webhook_token = if !existing.webhook_token.trim().is_empty() {
                    existing.webhook_token
                } else {
                    Uuid::new_v4().simple().to_string()
                };
            } else {
                wf.webhook_token = trimmed_tok.to_string();
            }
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

pub(super) async fn rotate_workflow_token(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<WorkflowDefinition> {
    let id = id.trim();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "工作流 ID 不能为空"));
    }
    let mut wf = st
        .coord
        .db
        .update_workflow_atomic(id, |mut existing| {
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

pub(super) async fn delete_workflow(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    let id = id.trim();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "工作流 ID 不能为空"));
    }
    st.coord
        .db
        .delete_workflow(id)
        .await
        .map_err(internal_err)?;
    if let Some(job_id) = st.coord.find_active_job_id("workflow", id) {
        let _ = st.coord.cancel_job(&job_id);
    }
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn run_workflow_manual(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    body: Option<Json<ManualWorkflowRunReq>>,
) -> ApiResult<WorkflowRunRecord> {
    if st.is_shutting_down() {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let id = id.trim();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "工作流 ID 不能为空"));
    }
    let wf = st
        .coord
        .db
        .get_workflow(id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "工作流不存在"))?;
    let mut req = body.map(|b| b.0).unwrap_or_default();
    let mut seen_entry_ids = std::collections::HashSet::with_capacity(req.entry_node_ids.len());
    req.entry_node_ids = req
        .entry_node_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && seen_entry_ids.insert(s.clone()))
        .collect();
    if req.entry_node_ids.len() > 256 {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "单次手动运行最多指定 256 个入口节点",
        ));
    }
    crate::workflow::validate_workflow_dag(&wf).map_err(bad_request_err)?;
    let permit = acquire_workflow_concurrency_permit(&st)?;
    let Some(wf_guard) = st.coord.try_reserve_workflow_run(&wf.id) else {
        return Err(err_resp(
            StatusCode::CONFLICT,
            format!("工作流 '{}' 正在运行中，请稍后再试", wf.name),
        ));
    };
    let run_id = Uuid::new_v4().to_string();

    if req.r#async {
        return spawn_async_manual_workflow(&st, wf, req, run_id, permit, wf_guard).await;
    }

    run_sync_manual_workflow(&st, wf, req, run_id, permit, wf_guard).await
}

pub(super) async fn list_workflow_runs_api(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Vec<WorkflowRunRecord>> {
    let id = id.trim();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "工作流 ID 不能为空"));
    }
    Ok(Json(
        st.coord
            .db
            .list_workflow_runs(id, 30)
            .await
            .map_err(internal_err)?,
    ))
}

pub(super) async fn trigger_workflow_webhook(
    State(st): State<ApiState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<WorkflowWebhookQuery>,
    headers: HeaderMap,
    raw_body: axum::body::Bytes,
) -> ApiResult<serde_json::Value> {
    if st.is_shutting_down() {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let id = id.trim();
    if id.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "工作流 ID 不能为空"));
    }
    let wf = st
        .coord
        .db
        .get_workflow(id)
        .await
        .map_err(internal_err)?
        .ok_or_else(|| err_resp(StatusCode::NOT_FOUND, "工作流不存在"))?;
    verify_workflow_webhook_token(&wf, &q.token, &headers)?;
    if !wf.enabled {
        return Err(err_resp(StatusCode::FORBIDDEN, "工作流已禁用"));
    }

    let payload = parse_webhook_payload(&raw_body);
    let entry_nodes = webhook_entry_node_ids(&wf);
    let permit = acquire_workflow_concurrency_permit(&st)?;

    if q.r#async {
        return spawn_async_webhook_workflow(&st, wf, entry_nodes, payload, permit);
    }

    run_sync_webhook_workflow(&st, wf, entry_nodes, payload, permit).await
}
