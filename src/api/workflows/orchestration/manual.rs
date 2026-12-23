use super::super::dto::ManualWorkflowRunReq;
use crate::api::{err_resp, internal_err, ApiResult, ApiState};
use crate::models::{WorkflowDefinition, WorkflowRunRecord};
use axum::{http::StatusCode, Json};
use chrono::Utc;

pub(in crate::api::workflows) async fn spawn_async_manual_workflow(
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

pub(in crate::api::workflows) async fn run_sync_manual_workflow(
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
