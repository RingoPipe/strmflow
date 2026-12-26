use super::ApiErr;
use crate::api::{bad_request_err, err_resp, ApiState};
use crate::models::{constant_time_eq, WorkflowDefinition};
use axum::http::{HeaderMap, StatusCode};
use chrono::Utc;
use std::sync::Arc;
use uuid::Uuid;

pub(in crate::api::workflows) fn prepare_new_workflow(
    wf: &mut WorkflowDefinition,
) -> Result<(), ApiErr> {
    let trimmed_id = wf.id.trim();
    if trimmed_id.is_empty() {
        wf.id = format!("wf-{}", &Uuid::new_v4().simple().to_string()[..10]);
    } else {
        if trimmed_id.contains('/')
            || trimmed_id.contains('\\')
            || trimmed_id.chars().any(|c| c.is_control())
        {
            return Err(err_resp(
                StatusCode::BAD_REQUEST,
                "工作流 ID 不能包含斜杠或控制字符",
            ));
        }
        wf.id = trimmed_id.to_string();
    }
    let trimmed_token = wf.webhook_token.trim();
    if trimmed_token.is_empty() {
        wf.webhook_token = Uuid::new_v4().simple().to_string();
    } else {
        wf.webhook_token = trimmed_token.to_string();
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

pub(in crate::api::workflows) fn normalize_and_validate_workflow_update(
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

pub(in crate::api::workflows) fn verify_workflow_webhook_token(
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

pub(in crate::api::workflows) fn webhook_entry_node_ids(wf: &WorkflowDefinition) -> Vec<String> {
    wf.nodes
        .iter()
        .filter(|n| n.kind == "trigger_webhook")
        .map(|n| n.id.clone())
        .collect()
}

pub(in crate::api::workflows) fn acquire_workflow_concurrency_permit(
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
