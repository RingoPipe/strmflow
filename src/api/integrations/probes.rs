use crate::api::config::target_origin_matches;
use crate::api::{bad_request_err, err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::{AlistTarget, CloudStatusRule, RcloneTarget};
use axum::{extract::State, http::StatusCode, Json};
use serde_json::json;
use std::sync::Arc;

pub(super) async fn test_rclone_target(
    State(st): State<ApiState>,
    Json(mut target): Json<RcloneTarget>,
) -> ApiResult<serde_json::Value> {
    if target.clear_password {
        target.password.clear();
    } else if target.password.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.rclone_targets.iter().find(|e| e.id == target.id) {
                if target_origin_matches(&target.host, &prev.host) {
                    target.password = prev.password.clone();
                }
            }
        }
    }
    let msg = st
        .coord
        .dispatcher
        .test_or_full_refresh_rclone(&target, false)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log("SUCCESS", "RcloneTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

pub(super) async fn action_rclone_full_refresh(
    State(st): State<ApiState>,
) -> ApiResult<serde_json::Value> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let results = st
        .coord
        .dispatcher
        .full_refresh_rclone_targets(&cfg.rclone_targets)
        .await;
    if results.is_empty() {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "未配置任何已启用的 Rclone 实例",
        ));
    }
    for r in &results {
        st.coord.emit_log("INFO", "QuickAction", r.clone());
    }
    Ok(Json(json!({ "results": results })))
}

pub(super) async fn action_sync_all_incremental(
    State(st): State<ApiState>,
) -> ApiResult<serde_json::Value> {
    if st.is_shutting_down() {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let drives = st.coord.db.list_drives().await.map_err(internal_err)?;
    if st.is_shutting_down() {
        return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
    }
    let drives_to_sync: Vec<String> = drives
        .into_iter()
        .filter(|d| !d.start_page_token.is_empty())
        .map(|d| d.drive_id)
        .collect();
    let triggered = drives_to_sync.len();
    if triggered > 0 {
        let coord = st.coord.clone();
        let sem = Arc::clone(&st.sync_all_semaphore);
        let mut shutdown_rx = st.shutdown_rx.clone();
        let spawned = st.spawn_background_task(async move {
            let mut drive_tasks = tokio::task::JoinSet::new();
            for did in drives_to_sync {
                if *shutdown_rx.borrow() || coord.is_shutting_down() {
                    break;
                }
                let permit = tokio::select! {
                    biased;
                    _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => break,
                    res = Arc::clone(&sem).acquire_owned() => match res {
                        Ok(permit) => permit,
                        Err(_) => break,
                    }
                };
                if *shutdown_rx.borrow() || coord.is_shutting_down() {
                    drop(permit);
                    break;
                }
                let coord = coord.clone();
                drive_tasks.spawn(async move {
                    let _permit = permit;
                    if let Err(err) = coord
                        .run_drive_incremental_sync(&did, "QuickActionSyncAll", false)
                        .await
                    {
                        tracing::error!(
                            component = "sync_all",
                            kind = "drive_sync",
                            drive_id = %did,
                            error = %err,
                            "Quick action sync-all incremental sync failed"
                        );
                        crate::metrics::record_background_error("sync_all", "drive_sync");
                        coord.emit_log(
                            "ERROR",
                            "QuickActionSyncAll",
                            format!("一键增量同步异常 ({}): {}", did, err),
                        );
                    }
                });
            }
            while let Some(res) = drive_tasks.join_next().await {
                crate::metrics::record_join_result("sync_all", res, Some(&coord));
            }
        });
        if !spawned {
            return Err(err_resp(StatusCode::SERVICE_UNAVAILABLE, "服务正在关闭"));
        }
    }
    Ok(Json(json!({
        "triggered_drives": triggered,
        "message": format!("已触发 {} 个网盘底座执行增量游标追赶", triggered)
    })))
}

pub(super) async fn test_alist_target(
    State(st): State<ApiState>,
    Json(mut target): Json<AlistTarget>,
) -> ApiResult<serde_json::Value> {
    if target.token.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.alist_targets.iter().find(|e| e.id == target.id) {
                if target_origin_matches(&target.host, &prev.host) {
                    target.token = prev.token.clone();
                }
            }
        }
    }
    let msg = st
        .coord
        .dispatcher
        .test_alist(&target)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log("SUCCESS", "AlistTest", msg.clone());
    Ok(Json(json!({ "message": msg })))
}

pub(super) async fn test_mount_rule(
    State(st): State<ApiState>,
    Json(rule): Json<CloudStatusRule>,
) -> ApiResult<serde_json::Value> {
    let policy = filemanager::MountSignFilePolicy::from_coordinator(&st.coord);
    let msg = st
        .coord
        .dispatcher
        .check_mount_rule_with_policy(&rule, policy)
        .await
        .map_err(fm_err)?;
    st.coord.emit_log("SUCCESS", "MountProbe", msg.clone());
    Ok(Json(json!({ "message": msg })))
}
