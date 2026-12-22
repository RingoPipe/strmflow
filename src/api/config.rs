#[cfg(test)]
pub(super) use super::services::config::{merge_preserved_config_secrets, validate_app_config};
use super::services::config::{
    put_config_service, validate_safe_path_no_traversal, validate_strm_base_url_optional,
};
use super::{internal_err, service_err, ApiResult, ApiState};
use crate::models::*;
use axum::{
    extract::{Query, State},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use std::collections::HashMap;

pub(super) fn router() -> Router<ApiState> {
    Router::new().route("/config", get(get_config).put(put_config_with_query))
}

pub(super) fn redact_account(mut acc: GoogleAccount) -> GoogleAccount {
    acc.email = mask_email(&acc.email);
    acc.client_id.clear();
    acc.client_secret.clear();
    acc.refresh_token.clear();
    acc.sa_private_key.clear();
    acc
}

fn is_sensitive_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
    ) || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("key")
        || lower.contains("auth")
        || lower.contains("password")
        || lower.contains("passwd")
        || lower.contains("credential")
        || lower.contains("bearer")
        || lower.contains("signature")
}

fn redact_sensitive_headers(headers: &mut HashMap<String, String>) {
    for (k, v) in headers.iter_mut() {
        if is_sensitive_header_name(k) {
            v.clear();
        }
    }
}

pub(super) fn merge_preserved_headers(
    incoming: &mut HashMap<String, String>,
    existing: &HashMap<String, String>,
) {
    for (k, v) in incoming.iter_mut() {
        if is_sensitive_header_name(k) && v.trim().is_empty() {
            if let Some(prev) = existing.get(k).or_else(|| {
                existing
                    .iter()
                    .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
                    .map(|(_, ev)| ev)
            }) {
                *v = prev.clone();
            }
        }
    }
}

fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match url::Url::parse(trimmed) {
        Ok(mut parsed) => {
            if parsed.password().is_none() && parsed.username().is_empty() {
                return trimmed.to_string();
            }
            let _ = parsed.set_password(None);
            let _ = parsed.set_username("");
            let mut out = parsed.to_string();
            if !trimmed.ends_with('/')
                && parsed.path() == "/"
                && parsed.query().is_none()
                && parsed.fragment().is_none()
                && out.ends_with('/')
            {
                out.pop();
            }
            out
        }
        Err(_) => {
            if trimmed.contains('@') {
                String::new()
            } else {
                trimmed.to_string()
            }
        }
    }
}

pub(super) fn merge_preserved_proxy_url(incoming: &str, existing: &str) -> String {
    let inc_trimmed = incoming.trim();
    if inc_trimmed.is_empty() {
        return String::new();
    }
    if !existing.trim().is_empty() && inc_trimmed == redact_proxy_url(existing).trim() {
        return existing.to_string();
    }
    incoming.to_string()
}

const DEFAULT_WECHAT_PROXY_URL: &str = "https://qyapi.weixin.qq.com";

fn normalized_http_origin(raw: &str) -> Option<(String, String, u16)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.trim();
    if host.is_empty() {
        return None;
    }
    let port = parsed
        .port()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    Some((scheme.to_string(), host.to_ascii_lowercase(), port))
}

pub(super) fn target_origin_matches(incoming: &str, existing: &str) -> bool {
    match (
        normalized_http_origin(incoming),
        normalized_http_origin(existing),
    ) {
        (Some(inc), Some(ext)) => inc == ext,
        _ => false,
    }
}

fn effective_wechat_proxy_url(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        DEFAULT_WECHAT_PROXY_URL
    } else {
        trimmed
    }
}

pub(super) fn wechat_origin_matches(incoming_proxy_url: &str, existing_proxy_url: &str) -> bool {
    target_origin_matches(
        effective_wechat_proxy_url(incoming_proxy_url),
        effective_wechat_proxy_url(existing_proxy_url),
    )
}

fn effective_telegram_api_base(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "https://api.telegram.org"
    } else {
        trimmed
    }
}

pub(super) fn telegram_origin_matches(incoming_api_base: &str, existing_api_base: &str) -> bool {
    target_origin_matches(
        effective_telegram_api_base(incoming_api_base),
        effective_telegram_api_base(existing_api_base),
    )
}

pub(super) fn redact_workflow_node_headers(wf: &mut WorkflowDefinition) {
    for node in &mut wf.nodes {
        if let Some(headers) = node
            .config
            .get_mut("headers")
            .and_then(|v| v.as_object_mut())
        {
            for (k, v) in headers.iter_mut() {
                if is_sensitive_header_name(k) {
                    *v = serde_json::Value::String(String::new());
                }
            }
        }
    }
}

fn workflow_node_same_origin(
    incoming_cfg: &serde_json::Value,
    existing_cfg: &serde_json::Value,
) -> bool {
    let Some(inc_url) = incoming_cfg.get("url").and_then(|v| v.as_str()) else {
        return false;
    };
    let Some(prev_url) = existing_cfg.get("url").and_then(|v| v.as_str()) else {
        return false;
    };
    target_origin_matches(inc_url, prev_url)
}

pub(super) fn merge_preserved_workflow_node_headers(
    incoming: &mut WorkflowDefinition,
    existing: &WorkflowDefinition,
) {
    for node in &mut incoming.nodes {
        let Some(prev) = existing.nodes.iter().find(|n| n.id == node.id) else {
            continue;
        };
        if !workflow_node_same_origin(&node.config, &prev.config) {
            continue;
        }
        let Some(prev_headers) = prev.config.get("headers").and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(inc_headers) = node
            .config
            .get_mut("headers")
            .and_then(|v| v.as_object_mut())
        else {
            continue;
        };
        for (k, v) in inc_headers.iter_mut() {
            if is_sensitive_header_name(k) && v.as_str().is_some_and(|s| s.trim().is_empty()) {
                if let Some(prev_val) =
                    prev_headers.get(k).and_then(|ev| ev.as_str()).or_else(|| {
                        prev_headers
                            .iter()
                            .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
                            .and_then(|(_, ev)| ev.as_str())
                    })
                {
                    *v = serde_json::Value::String(prev_val.to_string());
                }
            }
        }
    }
}

pub(super) fn redact_workflow(mut wf: WorkflowDefinition) -> WorkflowDefinition {
    wf.webhook_token.clear();
    redact_workflow_node_headers(&mut wf);
    wf
}

pub(super) fn redact_config(mut cfg: AppConfig) -> AppConfig {
    cfg.auth.password.clear();
    cfg.auth.api_token.clear();
    cfg.oauth_draft.client_id.clear();
    cfg.oauth_draft.client_secret.clear();
    cfg.server.metrics_token.clear();
    cfg.server.gd_webhook_secret.clear();
    cfg.google.proxy_url = redact_proxy_url(&cfg.google.proxy_url);
    cfg.emby_webhook.callback_secret.clear();
    cfg.moviepilot.api_key.clear();
    cfg.moviepilot.clear_api_key = false;
    cfg.telegram.bot_token.clear();
    cfg.telegram.tmdb_api_key.clear();
    cfg.telegram.clear_tmdb_api_key = false;
    cfg.wechat.appsecret.clear();
    cfg.wechat.bot_webhook_key.clear();
    redact_sensitive_headers(&mut cfg.custom_notify.headers);
    for srv in &mut cfg.emby_servers {
        srv.api_key.clear();
    }
    for rc in &mut cfg.rclone_targets {
        rc.password.clear();
        rc.clear_password = false;
    }
    for al in &mut cfg.alist_targets {
        al.token.clear();
    }
    for wh in &mut cfg.outbound_webhooks {
        wh.secret.clear();
        wh.clear_secret = false;
        redact_sensitive_headers(&mut wh.headers);
    }
    cfg.update.watchtower_token.clear();
    cfg.update.clear_watchtower_token = false;
    cfg
}

pub(super) fn merge_oauth_draft_secrets(
    mut draft: OAuthAppDraft,
    existing: &OAuthAppDraft,
) -> OAuthAppDraft {
    if draft.client_id.trim().is_empty() {
        draft.client_id = existing.client_id.clone();
    }
    if draft.client_secret.trim().is_empty() {
        draft.client_secret = existing.client_secret.clone();
    }
    draft
}

pub(super) async fn resolve_oauth_draft_secrets(
    st: &ApiState,
    mut draft: OAuthAppDraft,
    existing: &OAuthAppDraft,
) -> OAuthAppDraft {
    let target_id = draft.target_account_id.trim().to_string();
    let source_id = if !target_id.is_empty() {
        target_id.clone()
    } else {
        draft.reuse_account_id.trim().to_string()
    };
    if !source_id.is_empty() {
        if let Ok(Some(src)) = st.coord.db.get_account(&source_id).await {
            if !src.is_service_account() {
                if draft.client_id.trim().is_empty() && !src.client_id.trim().is_empty() {
                    draft.client_id = src.client_id;
                }
                if draft.client_secret.trim().is_empty() && !src.client_secret.trim().is_empty() {
                    draft.client_secret = src.client_secret;
                }
                if !target_id.is_empty()
                    && draft.login_hint.trim().is_empty()
                    && !src.email.trim().is_empty()
                {
                    draft.login_hint = src.email;
                }
            }
        }
    }
    merge_oauth_draft_secrets(draft, existing)
}

pub(super) fn validate_sync_task(task: &SyncTask) -> Result<(), String> {
    if !task.max_delete_ratio.is_finite()
        || task.max_delete_ratio < 0.0
        || task.max_delete_ratio > 1.0
    {
        return Err("max_delete_ratio 必须在 0.0 到 1.0 之间".to_string());
    }
    if task.max_delete_count > 1_000_000 {
        return Err("max_delete_count 不能超过 1000000".to_string());
    }
    if task.num_threads > 512 {
        return Err("num_threads 不能超过 512".to_string());
    }
    if task.meta_download_cap > 512 {
        return Err("meta_download_cap 不能超过 512".to_string());
    }
    if task.meta_upload_streams > 512 {
        return Err("meta_upload_streams 不能超过 512".to_string());
    }
    if task.meta_upload_cap > 512 {
        return Err("meta_upload_cap 不能超过 512".to_string());
    }
    if task.poll_interval_seconds > 2_592_000 {
        return Err("poll_interval_seconds 不能超过 2592000".to_string());
    }
    if task.full_sync_interval_hours > 8_760 {
        return Err("full_sync_interval_hours 不能超过 8760".to_string());
    }
    if task.min_video_size_mb > 1_048_576 {
        return Err("min_video_size_mb 不能超过 1048576".to_string());
    }

    validate_safe_path_no_traversal("strm_output_dir", &task.strm_output_dir, false)?;
    validate_safe_path_no_traversal("local_mount_root", &task.local_mount_root, true)?;
    validate_safe_path_no_traversal("cloud_monitor_path", &task.cloud_monitor_path, true)?;
    validate_strm_base_url_optional("cloud_base_url", &task.cloud_base_url)?;

    for (idx, m) in task.folder_mappings.iter().enumerate() {
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].cloud_path", idx),
            &m.cloud_path,
            true,
        )?;
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].strm_sub_dir", idx),
            &m.strm_sub_dir,
            true,
        )?;
        validate_safe_path_no_traversal(
            &format!("folder_mappings[{}].local_mount_path", idx),
            &m.local_mount_path,
            true,
        )?;
    }

    Ok(())
}

async fn get_config(State(st): State<ApiState>) -> ApiResult<AppConfig> {
    let cfg = st.coord.db.load_config().map_err(internal_err)?;
    Ok(Json(redact_config(cfg)))
}

#[derive(Deserialize, Default)]
struct PutConfigQuery {
    #[serde(default)]
    restore: bool,
}

#[cfg(test)]
async fn put_config(
    State(st): State<ApiState>,
    Json(incoming): Json<AppConfig>,
) -> ApiResult<AppConfig> {
    put_config_with_query(State(st), Query(PutConfigQuery::default()), Json(incoming)).await
}

async fn put_config_with_query(
    State(st): State<ApiState>,
    Query(query): Query<PutConfigQuery>,
    Json(incoming): Json<AppConfig>,
) -> ApiResult<AppConfig> {
    let saved_cfg = put_config_service(&st, incoming, query.restore)
        .await
        .map_err(service_err)?;
    Ok(Json(redact_config(saved_cfg)))
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "tests/config/mod.rs"]
mod tests;
