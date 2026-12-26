use crate::api::config::target_origin_matches;
use crate::api::{bad_request_err, err_resp, fm_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::{AlistTarget, CloudStatusRule, RcloneTarget};
use axum::{extract::State, http::StatusCode, Json};
use serde_json::json;
use std::sync::Arc;

const MAX_PROBE_HOST_BYTES: usize = 2048;
const MAX_MOUNT_PATH_BYTES: usize = 4096;
const MAX_MOUNT_NAME_BYTES: usize = 256;
const GENERIC_INTERNAL_ERR_MSG: &str = "内部服务错误，请查看服务端日志";

fn sanitized_internal_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!(error = %e, "Integrations probe API internal error");
    err_resp(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_INTERNAL_ERR_MSG)
}

fn validate_probe_host(host: &str) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if host.chars().any(char::is_control) {
        return Err(bad_request_err("目标地址长度超限或包含非法字符"));
    }
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return Err(bad_request_err("目标地址不能为空"));
    }
    if trimmed.len() > MAX_PROBE_HOST_BYTES {
        return Err(bad_request_err("目标地址长度超限或包含非法字符"));
    }
    Ok(())
}

fn validate_mount_rule(
    rule: &CloudStatusRule,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if rule.name.len() > MAX_MOUNT_NAME_BYTES || rule.name.chars().any(char::is_control) {
        return Err(bad_request_err("挂载规则名称长度超限或包含非法字符"));
    }
    if rule.sign_file.len() > MAX_MOUNT_PATH_BYTES || rule.sign_file.chars().any(char::is_control) {
        return Err(bad_request_err("探测文件路径长度超限或包含非法字符"));
    }
    if rule.sign_file_url.len() > MAX_PROBE_HOST_BYTES
        || rule.sign_file_url.chars().any(char::is_control)
    {
        return Err(bad_request_err("探测地址长度超限或包含非法字符"));
    }
    Ok(())
}

pub(super) async fn test_rclone_target(
    State(st): State<ApiState>,
    Json(mut target): Json<RcloneTarget>,
) -> ApiResult<serde_json::Value> {
    validate_probe_host(&target.host)?;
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
    let cfg = st.coord.db.load_config().map_err(sanitized_internal_err)?;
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
    let drives = st
        .coord
        .db
        .list_drives()
        .await
        .map_err(sanitized_internal_err)?;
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
    validate_probe_host(&target.host)?;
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
    validate_mount_rule(&rule)?;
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

#[cfg(test)]
mod probe_validation_tests {
    use super::*;

    #[test]
    fn probe_host_and_internal_error_sanitization() {
        assert!(validate_probe_host("http://127.0.0.1:5572").is_ok());
        assert_eq!(
            validate_probe_host("   ").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_probe_host("http://127.0.0.1\r\n").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_probe_host(&"h".repeat(MAX_PROBE_HOST_BYTES + 1))
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        let bad_rule = CloudStatusRule {
            id: "r1".into(),
            name: "bad\nname".into(),
            enabled: true,
            sign_file: "/mnt/sign".into(),
            sign_file_url: String::new(),
        };
        assert_eq!(
            validate_mount_rule(&bad_rule).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        let (code, body) = sanitized_internal_err("internal db path /tmp/secret.db");
        assert_eq!(code, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body.0["error"], GENERIC_INTERNAL_ERR_MSG);
    }
}
