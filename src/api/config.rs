use super::{err_resp, fm_err, internal_err, ApiResult, ApiState};
use crate::filemanager;
use crate::models::*;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;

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

struct PreparedConfigSecrets {
    config: AppConfig,
    pending_plaintext_password: Option<String>,
}

fn prepare_preserved_config_secrets(
    mut incoming: AppConfig,
    existing: &AppConfig,
    preserve_oauth_draft: bool,
) -> PreparedConfigSecrets {
    incoming.auth.username = incoming.auth.username.trim().to_string();
    let auth_enabled_transition = !existing.auth.enabled && incoming.auth.enabled;
    let username_changed = incoming.auth.username != existing.auth.username;
    let (password_changed, pending_plaintext_password) = if incoming.auth.password.trim().is_empty()
    {
        incoming.auth.password = existing.auth.password.clone();
        (false, None)
    } else if is_password_hashed(&incoming.auth.password)
        && incoming.auth.password == existing.auth.password
    {
        (false, None)
    } else {
        let raw_password = std::mem::take(&mut incoming.auth.password);
        (true, Some(raw_password))
    };

    let should_rotate_token = auth_enabled_transition || username_changed || password_changed;
    if should_rotate_token {
        if incoming.auth.api_token.trim().is_empty()
            || incoming.auth.api_token == existing.auth.api_token
        {
            incoming.auth.api_token = Uuid::new_v4().to_string();
        }
    } else {
        if incoming.auth.api_token.trim().is_empty() {
            incoming.auth.api_token = existing.auth.api_token.clone();
        }
        if incoming.auth.api_token.trim().is_empty() {
            incoming.auth.api_token = Uuid::new_v4().to_string();
        }
    }
    incoming.oauth_draft = if preserve_oauth_draft {
        existing.oauth_draft.clone()
    } else {
        merge_oauth_draft_secrets(incoming.oauth_draft, &existing.oauth_draft)
    };
    if incoming.server.gd_webhook_secret.trim().is_empty() {
        incoming.server.gd_webhook_secret = existing.server.gd_webhook_secret.clone();
    }
    if incoming.server.gd_webhook_secret.trim().is_empty() {
        incoming.server.gd_webhook_secret = Uuid::new_v4().simple().to_string();
    }
    incoming.google.proxy_url =
        merge_preserved_proxy_url(&incoming.google.proxy_url, &existing.google.proxy_url);
    if incoming.emby_webhook.callback_secret.trim().is_empty() {
        incoming.emby_webhook.callback_secret = existing.emby_webhook.callback_secret.clone();
    }
    if incoming.emby_webhook.callback_secret.trim().is_empty() {
        incoming.emby_webhook.callback_secret = Uuid::new_v4().simple().to_string();
    }
    if incoming.moviepilot.clear_api_key {
        incoming.moviepilot.api_key.clear();
    } else if incoming.moviepilot.api_key.trim().is_empty()
        && target_origin_matches(&incoming.moviepilot.host, &existing.moviepilot.host)
    {
        incoming.moviepilot.api_key = existing.moviepilot.api_key.clone();
    }
    incoming.moviepilot.clear_api_key = false;
    if incoming.server.metrics_token.trim().is_empty() {
        incoming.server.metrics_token = existing.server.metrics_token.clone();
    }
    if telegram_origin_matches(
        &incoming.telegram.api_base_url,
        &existing.telegram.api_base_url,
    ) && incoming.telegram.bot_token.trim().is_empty()
    {
        incoming.telegram.bot_token = existing.telegram.bot_token.clone();
    }
    if incoming.telegram.clear_tmdb_api_key {
        incoming.telegram.tmdb_api_key.clear();
    } else if incoming.telegram.tmdb_api_key.trim().is_empty() {
        incoming.telegram.tmdb_api_key = existing.telegram.tmdb_api_key.clone();
    }
    incoming.telegram.clear_tmdb_api_key = false;
    if wechat_origin_matches(&incoming.wechat.proxy_url, &existing.wechat.proxy_url) {
        if incoming.wechat.appsecret.trim().is_empty() {
            incoming.wechat.appsecret = existing.wechat.appsecret.clone();
        }
        if incoming.wechat.bot_webhook_key.trim().is_empty() {
            incoming.wechat.bot_webhook_key = existing.wechat.bot_webhook_key.clone();
        }
    }
    if target_origin_matches(&incoming.custom_notify.url, &existing.custom_notify.url) {
        merge_preserved_headers(
            &mut incoming.custom_notify.headers,
            &existing.custom_notify.headers,
        );
    }

    for srv in &mut incoming.emby_servers {
        if srv.api_key.trim().is_empty() {
            if let Some(prev) = existing.emby_servers.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
    for rc in &mut incoming.rclone_targets {
        if rc.clear_password {
            rc.password.clear();
        } else if rc.password.trim().is_empty() {
            if let Some(prev) = existing.rclone_targets.iter().find(|e| e.id == rc.id) {
                if target_origin_matches(&rc.host, &prev.host) {
                    rc.password = prev.password.clone();
                }
            }
        }
        rc.clear_password = false;
    }
    for al in &mut incoming.alist_targets {
        if al.token.trim().is_empty() {
            if let Some(prev) = existing.alist_targets.iter().find(|e| e.id == al.id) {
                if target_origin_matches(&al.host, &prev.host) {
                    al.token = prev.token.clone();
                }
            }
        }
    }
    for wh in &mut incoming.outbound_webhooks {
        if wh.clear_secret {
            wh.secret.clear();
        }
        if let Some(prev) = existing.outbound_webhooks.iter().find(|e| e.id == wh.id) {
            if target_origin_matches(&wh.url, &prev.url) {
                if !wh.clear_secret && wh.secret.trim().is_empty() {
                    wh.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut wh.headers, &prev.headers);
            }
        }
        wh.clear_secret = false;
    }
    if incoming.update.clear_watchtower_token {
        incoming.update.watchtower_token.clear();
    } else if incoming.update.watchtower_token.trim().is_empty()
        && target_origin_matches(
            &incoming.update.watchtower_url,
            &existing.update.watchtower_url,
        )
    {
        incoming.update.watchtower_token = existing.update.watchtower_token.clone();
    }
    incoming.update.clear_watchtower_token = false;
    incoming.update.channel = match incoming.update.channel.trim().to_ascii_lowercase().as_str() {
        "stable" => "stable".to_string(),
        "dev" => "dev".to_string(),
        _ => "auto".to_string(),
    };
    incoming.update.check_interval_hours = incoming.update.check_interval_hours.clamp(1, 168);
    PreparedConfigSecrets {
        config: incoming,
        pending_plaintext_password,
    }
}

#[cfg(test)]
pub(super) fn merge_preserved_config_secrets(
    incoming: AppConfig,
    existing: &AppConfig,
) -> AppConfig {
    let mut prepared = prepare_preserved_config_secrets(incoming, existing, true);
    if let Some(raw_password) = prepared.pending_plaintext_password {
        prepared.config.auth.password = hash_password(&raw_password);
    }
    prepared.config
}

fn validate_http_url_optional(field: &str, raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{} contains invalid control characters", field));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| format!("{} must be a valid http:// or https:// URL", field))?;
    match parsed.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(format!(
                "{} has unsupported URL scheme '{}' (only http and https are permitted)",
                field, scheme
            ));
        }
    }
    if parsed
        .host_str()
        .map(|h| h.trim().is_empty())
        .unwrap_or(true)
    {
        return Err(format!("{} must include a valid host", field));
    }
    Ok(())
}

fn validate_proxy_url_optional(
    field: &str,
    raw: &str,
    policy: &crate::outbound::OutboundPolicy,
) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    policy
        .validate_proxy_url(trimmed)
        .map(|_| ())
        .map_err(|e| format!("{}: {}", field, e))
}

fn validate_safe_path_no_traversal(
    field: &str,
    raw: &str,
    allow_empty: bool,
) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        if allow_empty {
            return Ok(());
        }
        return Err(format!("{} must not be empty", field));
    }
    if trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{} contains invalid control characters", field));
    }
    let normalized = trimmed.replace('\\', "/");
    for comp in Path::new(&normalized).components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err(format!("{} must not contain '..' path traversal", field));
        }
    }
    Ok(())
}

fn validate_strm_base_url_optional(field: &str, raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Ok(());
    }
    if raw.contains('\0') || raw.chars().any(|c| c.is_control()) {
        return Err(format!("{} contains invalid control characters", field));
    }
    Ok(())
}

fn validate_gd_webhook_path(raw: &str) -> Result<(), String> {
    if !raw.starts_with('/') {
        return Err("server.gd_webhook_path must start with '/'".to_string());
    }
    if raw.contains('\0') || raw.chars().any(|c| c.is_control()) {
        return Err("server.gd_webhook_path contains invalid control characters".to_string());
    }
    if raw.chars().any(|c| c.is_whitespace()) {
        return Err("server.gd_webhook_path must not contain whitespace".to_string());
    }
    if raw.contains('?') || raw.contains('#') {
        return Err("server.gd_webhook_path must not contain '?' or '#'".to_string());
    }
    if raw.contains('\\') {
        return Err("server.gd_webhook_path must not contain backslashes".to_string());
    }
    if raw.contains('%') {
        return Err(
            "server.gd_webhook_path must not contain percent-encoded sequences".to_string(),
        );
    }
    let rest = &raw[1..];
    if rest.is_empty() {
        return Err("server.gd_webhook_path must contain at least one path segment".to_string());
    }
    let mut first_seg = None;
    for seg in rest.split('/') {
        if seg.is_empty() {
            return Err("server.gd_webhook_path must not contain empty path segments".to_string());
        }
        if seg == "." || seg == ".." {
            return Err(
                "server.gd_webhook_path must not contain '.' or '..' path segments".to_string(),
            );
        }
        if first_seg.is_none() {
            first_seg = Some(seg);
        }
    }
    const RESERVED_PREFIXES: &[&str] =
        &["api", "healthz", "readyz", "metrics", "oauth", "webhooks"];
    if let Some(first) = first_seg {
        if RESERVED_PREFIXES
            .iter()
            .any(|prefix| first.eq_ignore_ascii_case(prefix))
        {
            return Err(format!(
                "server.gd_webhook_path must not use reserved prefix '/{}'",
                first.to_ascii_lowercase()
            ));
        }
    }
    Ok(())
}

fn validate_oauth_redirect_uri_optional(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    validate_http_url_optional("server.oauth_redirect_uri", trimmed)?;
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| "server.oauth_redirect_uri must be a valid http(s) URL".to_string())?;
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("server.oauth_redirect_uri must not contain '?' or '#'".to_string());
    }
    Ok(())
}

pub(super) fn validate_app_config(cfg: &AppConfig) -> Result<(), String> {
    if cfg.auth.username.trim().is_empty() {
        return Err("auth.username must not be empty".to_string());
    }
    validate_gd_webhook_path(&cfg.server.gd_webhook_path)?;
    if !cfg.google.qps_limit.is_finite()
        || cfg.google.qps_limit < 0.1
        || cfg.google.qps_limit > 1000.0
    {
        return Err("google.qps_limit must be between 0.1 and 1000.0".to_string());
    }
    if cfg.google.list_delay_ms > 60_000 {
        return Err("google.list_delay_ms must be <= 60000".to_string());
    }
    if cfg.server.debounce_seconds > 86_400 {
        return Err("server.debounce_seconds must be <= 86400".to_string());
    }
    if cfg.server.rclone_wait_seconds > 3_600 {
        return Err("server.rclone_wait_seconds must be <= 3600".to_string());
    }
    if cfg.server.fallback_poll_minutes > 43_200 {
        return Err("server.fallback_poll_minutes must be <= 43200".to_string());
    }
    if cfg.logging.log_max_size_mb > 10_240
        || (cfg.logging.log_save_enabled && cfg.logging.log_max_size_mb == 0)
    {
        return Err(
            "logging.log_max_size_mb must be between 1 and 10240 when log_save_enabled is true"
                .to_string(),
        );
    }
    if cfg.logging.retention_days > 3_650
        || (cfg.logging.cleanup_enabled && cfg.logging.retention_days == 0)
    {
        return Err(
            "logging.retention_days must be between 1 and 3650 when cleanup_enabled is true"
                .to_string(),
        );
    }
    crate::logging::try_env_filter_from_log_level(&cfg.logging.log_level)?;
    let cleanup_cron = cfg.logging.cleanup_cron.trim();
    if cfg.logging.cleanup_enabled || !cleanup_cron.is_empty() {
        crate::workflow::validate_cron_expr(cleanup_cron)
            .map_err(|e| format!("日志清理 Cron 表达式无效: {}", e))?;
    }
    if cfg.strm_defaults.default_min_video_size_mb > 1_048_576 {
        return Err("strm_defaults.default_min_video_size_mb must be <= 1048576".to_string());
    }

    let outbound_policy = crate::outbound::OutboundPolicy::from_config_and_env(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    validate_http_url_optional("server.public_url", &cfg.server.public_url)?;
    if cfg.server.restrict_to_domain && cfg.server.public_url.trim().is_empty() {
        return Err(
            "server.public_url must be configured with a valid http(s) host when server.restrict_to_domain is enabled"
                .to_string(),
        );
    }
    validate_oauth_redirect_uri_optional(&cfg.server.oauth_redirect_uri)?;
    validate_proxy_url_optional("google.proxy_url", &cfg.google.proxy_url, &outbound_policy)?;
    validate_strm_base_url_optional(
        "strm_defaults.default_cloud_base_url",
        &cfg.strm_defaults.default_cloud_base_url,
    )?;
    validate_http_url_optional("telegram.api_base_url", &cfg.telegram.api_base_url)?;
    validate_http_url_optional("wechat.proxy_url", &cfg.wechat.proxy_url)?;
    validate_http_url_optional("wechat.default_pic_url", &cfg.wechat.default_pic_url)?;
    validate_http_url_optional("wechat.default_link_url", &cfg.wechat.default_link_url)?;
    validate_http_url_optional("custom_notify.url", &cfg.custom_notify.url)?;
    validate_http_url_optional("moviepilot.host", &cfg.moviepilot.host)?;
    if !(1..=15).contains(&cfg.moviepilot.timeout_seconds) {
        return Err("moviepilot.timeout_seconds must be between 1 and 15".to_string());
    }

    for (idx, srv) in cfg.emby_servers.iter().enumerate() {
        validate_http_url_optional(&format!("emby_servers[{}].host", idx), &srv.host)?;
        validate_http_url_optional(
            &format!("emby_servers[{}].public_host", idx),
            &srv.public_host,
        )?;
    }
    for (idx, rc) in cfg.rclone_targets.iter().enumerate() {
        validate_http_url_optional(&format!("rclone_targets[{}].host", idx), &rc.host)?;
    }
    for (idx, al) in cfg.alist_targets.iter().enumerate() {
        validate_http_url_optional(&format!("alist_targets[{}].host", idx), &al.host)?;
    }
    for (idx, wh) in cfg.outbound_webhooks.iter().enumerate() {
        validate_http_url_optional(&format!("outbound_webhooks[{}].url", idx), &wh.url)?;
    }
    for (idx, rule) in cfg.mount_checks.iter().enumerate() {
        validate_safe_path_no_traversal(
            &format!("mount_checks[{}].sign_file", idx),
            &rule.sign_file,
            true,
        )?;
        validate_http_url_optional(
            &format!("mount_checks[{}].sign_file_url", idx),
            &rule.sign_file_url,
        )?;
    }

    validate_safe_path_no_traversal(
        "strm_defaults.default_strm_output_root",
        &cfg.strm_defaults.default_strm_output_root,
        true,
    )?;
    validate_safe_path_no_traversal("logging.log_dir", &cfg.logging.log_dir, true)?;
    for (idx, root) in cfg.file_manager_roots.iter().enumerate() {
        validate_safe_path_no_traversal(
            &format!("file_manager_roots[{}].path", idx),
            &root.path,
            false,
        )?;
    }

    Ok(())
}

pub(super) fn validate_sync_task(task: &SyncTask) -> Result<(), String> {
    if !task.max_delete_ratio.is_finite()
        || task.max_delete_ratio < 0.0
        || task.max_delete_ratio > 1.0
    {
        return Err("max_delete_ratio must be between 0.0 and 1.0".to_string());
    }
    if task.max_delete_count > 1_000_000 {
        return Err("max_delete_count must be <= 1000000".to_string());
    }
    if task.num_threads > 512 {
        return Err("num_threads must be <= 512".to_string());
    }
    if task.meta_download_cap > 512 {
        return Err("meta_download_cap must be <= 512".to_string());
    }
    if task.meta_upload_streams > 512 {
        return Err("meta_upload_streams must be <= 512".to_string());
    }
    if task.meta_upload_cap > 512 {
        return Err("meta_upload_cap must be <= 512".to_string());
    }
    if task.poll_interval_seconds > 2_592_000 {
        return Err("poll_interval_seconds must be <= 2592000".to_string());
    }
    if task.full_sync_interval_hours > 8_760 {
        return Err("full_sync_interval_hours must be <= 8760".to_string());
    }
    if task.min_video_size_mb > 1_048_576 {
        return Err("min_video_size_mb must be <= 1048576".to_string());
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
    let existing = st.coord.db.load_config().map_err(internal_err)?;
    let prepared = prepare_preserved_config_secrets(incoming, &existing, !query.restore);
    let mut cfg = prepared.config;
    cfg.server.brand_icon = normalize_brand_icon(&cfg.server.brand_icon);
    validate_app_config(&cfg).map_err(|msg| err_resp(StatusCode::BAD_REQUEST, msg))?;

    if let Some(raw_password) = prepared.pending_plaintext_password {
        let permit = std::sync::Arc::clone(&st.login_verify_semaphore)
            .try_acquire_owned()
            .map_err(|_| {
                err_resp(
                    StatusCode::TOO_MANY_REQUESTS,
                    "密码加密处理繁忙，请稍后重试",
                )
            })?;
        cfg.auth.password = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            hash_password(&raw_password)
        })
        .await
        .map_err(|join_err| internal_err(anyhow::anyhow!("密码加密任务异常: {}", join_err)))?;
    }

    let mount_policy = filemanager::MountSignFilePolicy::from_coordinator(&st.coord);
    let mut mount_sign_files_to_probe: Vec<String> = Vec::new();
    for rule in &cfg.mount_checks {
        let sign_file = rule.sign_file.trim();
        if sign_file.is_empty() {
            continue;
        }
        filemanager::validate_mount_sign_file_lexical(&mount_policy, sign_file).map_err(fm_err)?;
        if !rule.enabled {
            continue;
        }
        let unchanged_enabled = existing
            .mount_checks
            .iter()
            .any(|prev| prev.enabled && prev.sign_file.trim() == sign_file);
        if !unchanged_enabled && !mount_sign_files_to_probe.iter().any(|p| p == sign_file) {
            mount_sign_files_to_probe.push(sign_file.to_string());
        }
    }

    let fm_roots: Vec<String> = if query.restore {
        cfg.file_manager_roots
            .iter()
            .map(|root| root.path.clone())
            .filter(|path| !path.trim().is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let new_default_strm = cfg
        .strm_defaults
        .default_strm_output_root
        .trim()
        .to_string();
    let unchanged_default_strm =
        new_default_strm == existing.strm_defaults.default_strm_output_root.trim();
    let raw_log_dir = cfg.logging.log_dir.clone();
    let new_log_dir = raw_log_dir.trim().to_string();
    let unchanged_log_dir = new_log_dir == existing.logging.log_dir.trim();

    let needs_blocking_fs = !fm_roots.is_empty()
        || !new_default_strm.is_empty()
        || !new_log_dir.is_empty()
        || !mount_sign_files_to_probe.is_empty();

    let validated_log_dir: Result<std::path::PathBuf, String> = if needs_blocking_fs {
        let sem = std::sync::Arc::clone(&st.blocking_fs_semaphore);
        let coord_bg = st.coord.clone();
        let policy_bg = mount_policy.clone();
        let validation_res = tokio::time::timeout(std::time::Duration::from_secs(12), async move {
            let fs_permit = sem.acquire_owned().await.map_err(|_| {
                err_resp(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "blocking fs semaphore closed",
                )
            })?;
            match tokio::task::spawn_blocking(
                move || -> anyhow::Result<Result<std::path::PathBuf, String>> {
                    let _permit = fs_permit;
                    for root_path in &fm_roots {
                        filemanager::validate_configured_local_root(&coord_bg, root_path, false)?;
                    }
                    if !new_default_strm.is_empty() {
                        if !unchanged_default_strm {
                            filemanager::validate_configured_local_root(
                                &coord_bg,
                                &new_default_strm,
                                false,
                            )?;
                        } else {
                            let p = std::path::Path::new(&new_default_strm);
                            if filemanager::is_protected_system_path(p)
                                || filemanager::is_in_data_dir(&coord_bg, p)
                            {
                                anyhow::bail!(
                                "{}禁止将受保护的系统目录或数据目录 '{}' 设为默认 STRM 输出目录",
                                filemanager::ACCESS_DENIED_PREFIX,
                                new_default_strm
                            );
                            }
                        }
                    }
                    let validated_log = if !new_log_dir.is_empty() {
                        if !unchanged_log_dir {
                            Ok(filemanager::validate_log_dir(&coord_bg, &new_log_dir)?)
                        } else {
                            let p = std::path::Path::new(&new_log_dir);
                            if filemanager::is_direct_symlink(p)
                                || filemanager::is_protected_system_path(p)
                                || filemanager::is_in_data_dir(&coord_bg, p)
                            {
                                anyhow::bail!(
                                "{}禁止将受保护的系统目录、数据目录或符号链接 '{}' 设为日志目录",
                                filemanager::ACCESS_DENIED_PREFIX,
                                new_log_dir
                            );
                            }
                            filemanager::validate_log_dir(&coord_bg, &new_log_dir)
                                .map_err(|e| e.to_string())
                        }
                    } else {
                        filemanager::validate_log_dir(&coord_bg, &raw_log_dir)
                            .map_err(|e| e.to_string())
                    };
                    for sf in &mount_sign_files_to_probe {
                        filemanager::validate_mount_sign_file_with_policy(&policy_bg, sf)?;
                    }
                    Ok(validated_log)
                },
            )
            .await
            {
                Ok(Ok(validated_log)) => Ok(validated_log),
                Ok(Err(e)) => Err(fm_err(e)),
                Err(join_err) => Err(internal_err(anyhow::anyhow!(
                    "系统路径与挂载标志文件校验任务异常: {}",
                    join_err
                ))),
            }
        })
        .await;
        match validation_res {
            Ok(Ok(validated_log)) => validated_log,
            Ok(Err(err)) => return Err(err),
            Err(_) => {
                return Err(err_resp(
                    StatusCode::BAD_REQUEST,
                    "路径或挂载标志文件校验超时（12s，疑似挂载卡死）",
                ));
            }
        }
    } else {
        filemanager::validate_log_dir(&st.coord, &raw_log_dir).map_err(|e| e.to_string())
    };

    st.coord
        .gdrive
        .reconfigure(
            &cfg.google.proxy_url,
            cfg.google.qps_limit,
            cfg.server.block_private_outbound,
            &cfg.server.outbound_allowlist,
        )
        .map_err(internal_err)?;
    st.coord.gdrive.set_list_delay_ms(cfg.google.list_delay_ms);
    st.coord.dispatcher.update_outbound_policy(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    let restore = query.restore;
    let (saved_cfg, (auth_changed, webhook_change)) = st
        .coord
        .db
        .update_config(move |live| {
            if !restore {
                cfg.file_manager_roots = live.file_manager_roots.clone();
                cfg.oauth_draft = live.oauth_draft.clone();
            } else {
                cfg.oauth_draft = merge_oauth_draft_secrets(cfg.oauth_draft, &live.oauth_draft);
            }
            let auth_changed = cfg.auth.api_token != live.auth.api_token
                || cfg.auth.password != live.auth.password
                || cfg.auth.username != live.auth.username
                || (!live.auth.enabled && cfg.auth.enabled);
            let public_url_changed = cfg.server.public_url.trim() != live.server.public_url.trim();
            let path_changed = cfg.server.gd_webhook_path != live.server.gd_webhook_path;
            let secret_changed =
                cfg.server.gd_webhook_secret.trim() != live.server.gd_webhook_secret.trim();
            let webhook_change = if public_url_changed || path_changed || secret_changed {
                let prev_path = path_changed.then(|| live.server.gd_webhook_path.clone());
                let prev_secret = secret_changed
                    .then(|| live.server.gd_webhook_secret.trim().to_string())
                    .filter(|s| !s.is_empty());
                Some((prev_path, prev_secret))
            } else {
                None
            };
            *live = cfg;
            Ok((auth_changed, webhook_change))
        })
        .await
        .map_err(internal_err)?;
    st.coord
        .update_logging_config_with_validated(saved_cfg.logging.clone(), validated_log_dir);
    if auth_changed {
        st.auth_sessions.lock().clear();
    }
    if let Some((prev_path, prev_secret)) = webhook_change {
        st.webhook_grace.lock().record_config_change(
            prev_path,
            prev_secret,
            super::WEBHOOK_CONFIG_GRACE_WINDOW,
        );
        let coord_bg = st.coord.clone();
        let _ = st.spawn_background_task(async move {
            let _ = crate::engine::reconcile_active_watch_channels(&coord_bg).await;
        });
    }
    st.coord
        .emit_log("INFO", "Config", "系统配置与插件参数已保存生效");
    Ok(Json(redact_config(saved_cfg)))
}

#[cfg(test)]
#[path = "tests/config.rs"]
mod tests;
