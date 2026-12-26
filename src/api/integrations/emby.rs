use super::emby_meta::{
    inspect_manual_emby_metadata, pull_manual_emby_metadata, CloudMetaSyncPolicy,
    EmbyForceRefreshInspectResp,
};
use super::emby_path::{is_http_url, resolve_manual_emby_refresh_path};
use crate::api::config::target_origin_matches;
use crate::api::{bad_request_err, default_true_fn, err_resp, fm_err, ApiResult, ApiState};
use crate::engine::SyncCoordinator;
use crate::filemanager::{
    check_blocking_fs_cancelled, collect_allowed_local_roots, run_blocking_fs_cancellable,
    BlockingFsTier,
};
use crate::integrations::{
    audit_emby_library, resolve_confined_audit_roots, scan_local_strms_sync, EmbyAuditReport,
    EmbyAuditRequest, EmbyManualRefreshMode, EmbyManualRefreshOptions, EmbyTestResult,
};
use crate::models::{AppConfig, EmbyServerConfig, SyncTask};
use axum::{
    extract::{Path as AxumPath, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};

const MAX_EMBY_HOST_BYTES: usize = 2048;
const MAX_EMBY_SERVER_ID_BYTES: usize = 128;
const MAX_EMBY_SERVER_NAME_BYTES: usize = 256;
const MAX_EMBY_TARGET_PATH_BYTES: usize = 4096;
const MAX_EMBY_AUDIT_SAMPLE_LIMIT: usize = 200;
const MIN_EMBY_AUDIT_TIMEOUT_MS: u64 = 100;
const MAX_EMBY_AUDIT_TIMEOUT_MS: u64 = 5_000;
const GENERIC_INTERNAL_ERR_MSG: &str = "内部服务错误，请查看服务端日志";

fn sanitized_internal_err(e: impl std::fmt::Display) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!(error = %e, "Emby API internal error");
    err_resp(StatusCode::INTERNAL_SERVER_ERROR, GENERIC_INTERNAL_ERR_MSG)
}

fn validate_emby_target_path(raw: &str) -> Result<&str, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(bad_request_err("请填写刷新路径"));
    }
    if trimmed.len() > MAX_EMBY_TARGET_PATH_BYTES || trimmed.chars().any(char::is_control) {
        return Err(bad_request_err("刷新路径长度超限或包含非法字符"));
    }
    Ok(trimmed)
}

fn validate_emby_server_id(raw: &str) -> Result<&str, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_EMBY_SERVER_ID_BYTES
        || trimmed.chars().any(char::is_control)
    {
        return Err(bad_request_err("媒体服务器 ID 无效"));
    }
    Ok(trimmed)
}

fn validate_optional_emby_id(
    raw: Option<&str>,
    field_name: &str,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) {
        if val.len() > MAX_EMBY_SERVER_ID_BYTES || val.chars().any(char::is_control) {
            return Err(bad_request_err(format!("{} 无效", field_name)));
        }
    }
    Ok(())
}

fn format_emby_rewrite_note(source_kind: &str, raw_input: &str, effective_path: &str) -> String {
    let safe_source = if is_http_url(raw_input) {
        sanitize_url_for_error(raw_input)
    } else {
        raw_input.to_string()
    };
    format!(
        "路径自动换算（{}）: {} -> {}",
        source_kind, safe_source, effective_path
    )
}

fn sanitize_url_for_error(raw_url: &str) -> String {
    match url::Url::parse(raw_url) {
        Ok(mut parsed) => {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.set_query(None);
            parsed.set_fragment(None);
            parsed.to_string()
        }
        Err(_) => "<invalid-url>".to_string(),
    }
}

fn collect_audit_candidate_roots(
    cfg: &AppConfig,
    tasks: &[SyncTask],
    task_id: Option<&str>,
) -> anyhow::Result<Vec<PathBuf>> {
    let mut raw_roots = Vec::new();
    if let Some(tid) = task_id.map(str::trim).filter(|s| !s.is_empty()) {
        let Some(task) = tasks.iter().find(|t| t.id == tid) else {
            anyhow::bail!("未找到指定同步任务: {}", tid);
        };
        raw_roots.extend(SyncCoordinator::collect_task_strm_roots(task));
    } else {
        for task in tasks {
            raw_roots.extend(SyncCoordinator::collect_task_strm_roots(task));
        }
        let default_root = cfg.strm_defaults.default_strm_output_root.trim();
        if !default_root.is_empty() {
            raw_roots.push(PathBuf::from(default_root));
        }
    }
    Ok(raw_roots)
}

pub(super) async fn test_emby_connection(
    State(st): State<ApiState>,
    Json(mut srv): Json<EmbyServerConfig>,
) -> ApiResult<EmbyTestResult> {
    let host_trimmed = srv.host.trim();
    if host_trimmed.is_empty()
        || host_trimmed.len() > MAX_EMBY_HOST_BYTES
        || srv.host.chars().any(char::is_control)
    {
        return Err(bad_request_err("媒体服务器地址长度超限或包含非法字符"));
    }
    if srv.name.len() > MAX_EMBY_SERVER_NAME_BYTES || srv.name.chars().any(char::is_control) {
        return Err(bad_request_err("媒体服务器名称长度超限或包含非法字符"));
    }
    if srv.api_key.chars().any(char::is_control) {
        return Err(bad_request_err("媒体服务器 API Key 包含非法字符"));
    }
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
    Json(mut req): Json<EmbyAuditRequest>,
) -> ApiResult<EmbyAuditReport> {
    let clean_server_id = validate_emby_server_id(&server_id)?;
    validate_optional_emby_id(req.task_id.as_deref(), "task_id")?;
    validate_optional_emby_id(req.library_id.as_deref(), "library_id")?;
    req.sample_limit = req.sample_limit.clamp(1, MAX_EMBY_AUDIT_SAMPLE_LIMIT);
    req.timeout_ms = req
        .timeout_ms
        .clamp(MIN_EMBY_AUDIT_TIMEOUT_MS, MAX_EMBY_AUDIT_TIMEOUT_MS);
    let cfg = st.coord.db.load_config().map_err(sanitized_internal_err)?;
    let Some(srv) = cfg.emby_servers.iter().find(|s| s.id == clean_server_id) else {
        return Err(err_resp(
            StatusCode::NOT_FOUND,
            format!("未找到媒体服务器: {}", clean_server_id),
        ));
    };
    let tasks = st
        .coord
        .db
        .list_tasks()
        .await
        .map_err(sanitized_internal_err)?;
    let raw_roots = collect_audit_candidate_roots(&cfg, &tasks, req.task_id.as_deref())
        .map_err(bad_request_err)?;
    let allowed_roots = collect_allowed_local_roots(&st.coord)
        .await
        .map_err(bad_request_err)?;
    let data_dir = st.coord.db.data_dir().map(Path::to_path_buf);

    let (scoped_roots, local_scan_res) = run_blocking_fs_cancellable(
        &st.coord,
        BlockingFsTier::Bulk,
        "媒体库 STRM 体检扫描",
        move |cancel| {
            let scoped_roots =
                resolve_confined_audit_roots(&raw_roots, data_dir.as_deref(), &allowed_roots);
            let scan_res =
                scan_local_strms_sync(&scoped_roots, data_dir.as_deref(), &allowed_roots, || {
                    check_blocking_fs_cancelled(&cancel, "媒体库 STRM 体检扫描")
                })?;
            Ok((scoped_roots, scan_res))
        },
    )
    .await
    .map_err(fm_err)?;

    let report = audit_emby_library(
        &st.coord.dispatcher,
        srv,
        &req,
        scoped_roots,
        local_scan_res,
    )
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
    let raw_input = validate_emby_target_path(&req.target_path)?;
    let tasks = st.coord.db.list_tasks().await.unwrap_or_default();
    let drives = st.coord.db.list_drives().await.unwrap_or_default();
    let resolved = resolve_manual_emby_refresh_path(raw_input, &tasks, &drives);
    if is_http_url(&resolved.effective_path) && resolved.rewritten_from.is_none() {
        return Err(bad_request_err(anyhow::anyhow!(
            "无法将云端直链 URL 匹配到已配置的 Cloud STRM 任务，请检查任务的云端 Base URL、协议类型和附加路径配置: {}",
            sanitize_url_for_error(&resolved.effective_path)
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
    let raw_input = validate_emby_target_path(&req.target_path)?;
    validate_optional_emby_id(req.server_id.as_deref(), "server_id")?;
    let cfg = st.coord.db.load_config().map_err(sanitized_internal_err)?;
    let tasks = st.coord.db.list_tasks().await.unwrap_or_default();
    let drives = st.coord.db.list_drives().await.unwrap_or_default();
    let resolved = resolve_manual_emby_refresh_path(raw_input, &tasks, &drives);
    if is_http_url(&resolved.effective_path) && resolved.rewritten_from.is_none() {
        return Err(bad_request_err(anyhow::anyhow!(
            "无法将云端直链 URL 匹配到已配置的 Cloud STRM 任务，请检查任务的云端 Base URL、协议类型和附加路径配置: {}",
            sanitize_url_for_error(&resolved.effective_path)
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
        let note = format_emby_rewrite_note(source_kind, raw_input, &resolved.effective_path);
        st.coord.emit_log("INFO", "EmbyForceRefresh", note.clone());
        msgs.push(note);
    }
    msgs.extend(pre_msgs);
    for entry in report.entries {
        let level = if entry.failed { "WARN" } else { "SUCCESS" };
        st.coord
            .emit_log(level, "EmbyForceRefresh", entry.message.clone());
        msgs.push(entry.message);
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

#[cfg(test)]
mod emby_hardening_tests {
    use super::*;

    #[test]
    fn sanitize_url_for_error_strips_userinfo_query_and_fragment() {
        let sanitized = sanitize_url_for_error(
            "https://admin:topsecret@cdn.example.com/a/b.mkv?token=leak#frag",
        );
        assert_eq!(sanitized, "https://cdn.example.com/a/b.mkv");
        assert!(!sanitized.contains("topsecret"));
        assert!(!sanitized.contains("leak"));
        assert_eq!(sanitize_url_for_error("not a url"), "<invalid-url>");
    }

    #[test]
    fn target_path_and_server_id_validators_reject_invalid_inputs() {
        assert_eq!(
            validate_emby_target_path("   ").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_emby_target_path("/media/a\0b").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_emby_target_path(&"x".repeat(MAX_EMBY_TARGET_PATH_BYTES + 1))
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_emby_target_path(" /media/ok ").unwrap(),
            "/media/ok"
        );

        assert_eq!(
            validate_emby_server_id(" ").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_emby_server_id("srv\nid").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_emby_server_id(&"s".repeat(MAX_EMBY_SERVER_ID_BYTES + 1))
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_emby_target_path("/media/a\r\nb").unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate_optional_emby_id(Some("bad\nid"), "task_id")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert!(validate_optional_emby_id(None, "task_id").is_ok());
    }

    #[test]
    fn format_emby_rewrite_note_redacts_cloud_url_credentials_and_tokens() {
        let note = format_emby_rewrite_note(
            "云端直链",
            "https://alice:secret@alist.example.com/d/Movies/a.mkv?sign=tok123#frag",
            "/strm/Movies/a.strm",
        );
        assert!(!note.contains("secret"));
        assert!(!note.contains("tok123"));
        assert!(note.contains("https://alist.example.com/d/Movies/a.mkv"));
        assert!(note.contains("/strm/Movies/a.strm"));
    }
}
