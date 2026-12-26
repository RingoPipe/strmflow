use super::emby_meta::{
    inspect_manual_emby_metadata, pull_manual_emby_metadata, CloudMetaSyncPolicy,
    EmbyForceRefreshInspectResp,
};
use super::emby_path::{is_http_url, resolve_manual_emby_refresh_path};
use crate::api::config::target_origin_matches;
use crate::api::{bad_request_err, default_true_fn, err_resp, internal_err, ApiResult, ApiState};
use crate::integrations::{
    audit_emby_library, EmbyAuditReport, EmbyAuditRequest, EmbyManualRefreshMode,
    EmbyManualRefreshOptions, EmbyTestResult,
};
use crate::models::EmbyServerConfig;
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;

pub(super) async fn test_emby_connection(
    State(st): State<ApiState>,
    Json(mut srv): Json<EmbyServerConfig>,
) -> ApiResult<EmbyTestResult> {
    if srv.api_key.trim().is_empty() {
        if let Ok(existing) = st.coord.db.load_config() {
            if let Some(prev) = existing.emby_servers.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
    let res = st
        .coord
        .dispatcher
        .test_emby_server(&srv)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log(
        "SUCCESS",
        "EmbyTest",
        format!(
            "{} '{}' 连接成功：{} v{}（共 {} 个媒体库）",
            srv.server_type.display_name(),
            srv.name,
            res.server_name,
            res.version,
            res.libraries.len()
        ),
    );
    Ok(Json(res))
}

pub(super) async fn emby_library_audit(
    State(st): State<ApiState>,
    AxumPath(server_id): AxumPath<String>,
    Json(req): Json<EmbyAuditRequest>,
) -> ApiResult<EmbyAuditReport> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let Some(srv) = cfg.emby_servers.iter().find(|s| s.id == server_id.trim()) else {
        return Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("未找到媒体服务器: {}", server_id),
        ));
    };
    let report = audit_emby_library(&st.coord, &st.coord.dispatcher, &cfg, srv, &req)
        .await
        .map_err(bad_request_err)?;
    st.coord.emit_log(
        "INFO",
        "EmbyAudit",
        format!(
            "{} '{}' 媒体库体检完成：服务端 {} 条，本地 {} 条，幽灵 {} 条，未入库 {} 条，无效 {} 条，302 死链 {} 条",
            srv.server_type.display_name(),
            srv.name,
            report.server_item_count,
            report.local_strm_count,
            report.ghost_server_items.len(),
            report.unindexed_local_strms.len(),
            report.invalid_strm_files.len(),
            report.dead_302_samples.len(),
        ),
    );
    Ok(Json(report))
}

#[derive(Deserialize)]
pub(super) struct EmbyForceRefreshInspectReq {
    pub target_path: String,
}

pub(super) async fn emby_force_refresh_inspect(
    State(st): State<ApiState>,
    Json(req): Json<EmbyForceRefreshInspectReq>,
) -> ApiResult<EmbyForceRefreshInspectResp> {
    let raw_input = req.target_path.trim();
    if raw_input.is_empty() {
        return Err(bad_request_err(anyhow::anyhow!("请填写刷新路径")));
    }
    let tasks = st.coord.db.list_tasks().await.unwrap_or_default();
    let drives = st.coord.db.list_drives().await.unwrap_or_default();
    let resolved = resolve_manual_emby_refresh_path(raw_input, &tasks, &drives);
    if is_http_url(&resolved.effective_path) && resolved.rewritten_from.is_none() {
        return Err(bad_request_err(anyhow::anyhow!(
            "无法将云端直链 URL 匹配到已配置的 Cloud STRM 任务，请检查任务的云端 Base URL、协议类型和附加路径配置: {}",
            resolved.effective_path
        )));
    }
    let inspect = inspect_manual_emby_metadata(&st.coord, &resolved, &tasks, &drives)
        .await
        .map_err(bad_request_err)?;
    Ok(Json(inspect))
}

#[derive(Deserialize)]
pub(super) struct EmbyForceRefreshReq {
    pub server_id: Option<String>,
    pub target_path: String,
    #[serde(default)]
    pub refresh_mode: Option<EmbyManualRefreshMode>,
    #[serde(default)]
    pub cloud_meta_sync: CloudMetaSyncPolicy,
    #[serde(default)]
    pub replace_all_metadata: bool,
    #[serde(default = "default_true_fn")]
    pub replace_all_images: bool,
    #[serde(default)]
    pub sync_external_subtitles: bool,
    #[serde(default)]
    pub extract_missing_media_info: bool,
}

pub(super) async fn emby_force_refresh(
    State(st): State<ApiState>,
    Json(req): Json<EmbyForceRefreshReq>,
) -> ApiResult<serde_json::Value> {
    if req.refresh_mode == Some(EmbyManualRefreshMode::SubtitlesOnly)
        && !req.sync_external_subtitles
        && !req.extract_missing_media_info
    {
        return Err(bad_request_err(anyhow::anyhow!(
            "仅神医同步模式请至少开启一项神医同步开关"
        )));
    }
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    let tasks = st.coord.db.list_tasks().await.unwrap_or_default();
    let drives = st.coord.db.list_drives().await.unwrap_or_default();
    let raw_input = req.target_path.trim();
    let resolved = resolve_manual_emby_refresh_path(raw_input, &tasks, &drives);
    if is_http_url(&resolved.effective_path) && resolved.rewritten_from.is_none() {
        return Err(bad_request_err(anyhow::anyhow!(
            "无法将云端直链 URL 匹配到已配置的 Cloud STRM 任务，请检查任务的云端 Base URL、协议类型和附加路径配置: {}",
            resolved.effective_path
        )));
    }

    let mut pre_msgs: Vec<String> = Vec::new();
    let mut pre_failed_count = 0usize;
    let mut meta_downloaded = 0usize;
    if req.cloud_meta_sync != CloudMetaSyncPolicy::None {
        let pull_summary =
            pull_manual_emby_metadata(&st.coord, &resolved, &tasks, &drives, req.cloud_meta_sync)
                .await
                .map_err(bad_request_err)?;
        meta_downloaded = pull_summary.downloaded;
        pre_failed_count = pull_summary.failed;
        for err_msg in &pull_summary.errors {
            st.coord
                .emit_log("WARN", "EmbyForceRefresh", err_msg.clone());
        }
        for msg in &pull_summary.messages {
            let level = if pull_summary.failed > 0 {
                "WARN"
            } else {
                "SUCCESS"
            };
            st.coord.emit_log(level, "EmbyForceRefresh", msg.clone());
        }
        if pull_summary.downloaded == 0 && pull_summary.failed > 0 {
            return Err(bad_request_err(anyhow::anyhow!(
                "{}",
                pull_summary.errors.join("；")
            )));
        }
        pre_msgs.extend(pull_summary.messages);
        pre_msgs.extend(pull_summary.errors);
    }

    let report = st
        .coord
        .dispatcher
        .manual_force_refresh_emby_report(
            &cfg.emby_servers,
            req.server_id.as_deref().filter(|s| !s.is_empty()),
            &resolved.effective_path,
            EmbyManualRefreshOptions {
                refresh_mode: req.refresh_mode,
                replace_all_metadata: req.replace_all_metadata,
                replace_all_images: req.replace_all_images,
                sync_external_subtitles: req.sync_external_subtitles,
                extract_missing_media_info: req.extract_missing_media_info,
            },
        )
        .await
        .map_err(bad_request_err)?;
    let mut msgs = Vec::with_capacity(report.entries.len() + pre_msgs.len() + 1);
    if let Some(source_kind) = resolved.rewritten_from {
        let note = format!(
            "路径自动换算（{}）: {} -> {}",
            source_kind, raw_input, resolved.effective_path
        );
        st.coord.emit_log("INFO", "EmbyForceRefresh", note.clone());
        msgs.push(note);
    }
    msgs.extend(pre_msgs);
    for entry in &report.entries {
        let level = if entry.failed { "WARN" } else { "SUCCESS" };
        st.coord
            .emit_log(level, "EmbyForceRefresh", entry.message.clone());
        msgs.push(entry.message.clone());
    }
    let failed_count = report.failed_count + pre_failed_count;
    let partial_failure = failed_count > 0;
    Ok(Json(json!({
        "results": msgs,
        "resolved_path": resolved.effective_path,
        "rewritten_from": resolved.rewritten_from,
        "meta_downloaded": meta_downloaded,
        "failed_count": failed_count,
        "partial_failure": partial_failure
    })))
}
