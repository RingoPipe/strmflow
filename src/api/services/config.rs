use super::{fm_service_err, internal_service_err, ServiceError};
use crate::api::config::{
    merge_oauth_draft_secrets, merge_preserved_headers, merge_preserved_proxy_url,
    target_origin_matches, telegram_origin_matches, wechat_origin_matches,
};
use crate::api::{ApiState, WEBHOOK_CONFIG_GRACE_WINDOW};
use crate::filemanager;
use crate::models::*;
use std::path::{Path, PathBuf};
use uuid::Uuid;

struct PreparedConfigSecrets {
    config: AppConfig,
    pending_plaintext_password: Option<String>,
}

fn prepare_auth_secrets(
    incoming: &mut AppConfig,
    existing: &AppConfig,
    preserve_oauth_draft: bool,
) -> Option<String> {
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

    let prev_draft = std::mem::take(&mut incoming.oauth_draft);
    incoming.oauth_draft = if preserve_oauth_draft {
        existing.oauth_draft.clone()
    } else {
        merge_oauth_draft_secrets(prev_draft, &existing.oauth_draft)
    };
    pending_plaintext_password
}

fn prepare_notification_and_integration_secrets(incoming: &mut AppConfig, existing: &AppConfig) {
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
}

fn preserve_emby_server_secrets(incoming: &mut [EmbyServerConfig], existing: &[EmbyServerConfig]) {
    for srv in incoming {
        if srv.api_key.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == srv.id) {
                if target_origin_matches(&srv.host, &prev.host) {
                    srv.api_key = prev.api_key.clone();
                }
            }
        }
    }
}

fn preserve_rclone_target_secrets(incoming: &mut [RcloneTarget], existing: &[RcloneTarget]) {
    for rc in incoming {
        if rc.clear_password {
            rc.password.clear();
        } else if rc.password.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == rc.id) {
                if target_origin_matches(&rc.host, &prev.host) {
                    rc.password = prev.password.clone();
                }
            }
        }
        rc.clear_password = false;
    }
}

fn preserve_alist_target_secrets(incoming: &mut [AlistTarget], existing: &[AlistTarget]) {
    for al in incoming {
        if al.token.trim().is_empty() {
            if let Some(prev) = existing.iter().find(|e| e.id == al.id) {
                if target_origin_matches(&al.host, &prev.host) {
                    al.token = prev.token.clone();
                }
            }
        }
    }
}

fn preserve_outbound_webhook_secrets(
    incoming: &mut [OutboundWebhookConfig],
    existing: &[OutboundWebhookConfig],
) {
    for wh in incoming {
        if wh.clear_secret {
            wh.secret.clear();
        }
        if let Some(prev) = existing.iter().find(|e| e.id == wh.id) {
            if target_origin_matches(&wh.url, &prev.url) {
                if !wh.clear_secret && wh.secret.trim().is_empty() {
                    wh.secret = prev.secret.clone();
                }
                merge_preserved_headers(&mut wh.headers, &prev.headers);
            }
        }
        wh.clear_secret = false;
    }
}

fn prepare_preserved_config_secrets(
    mut incoming: AppConfig,
    existing: &AppConfig,
    preserve_oauth_draft: bool,
) -> PreparedConfigSecrets {
    let pending_plaintext_password =
        prepare_auth_secrets(&mut incoming, existing, preserve_oauth_draft);
    prepare_notification_and_integration_secrets(&mut incoming, existing);
    preserve_emby_server_secrets(&mut incoming.emby_servers, &existing.emby_servers);
    preserve_rclone_target_secrets(&mut incoming.rclone_targets, &existing.rclone_targets);
    preserve_alist_target_secrets(&mut incoming.alist_targets, &existing.alist_targets);
    preserve_outbound_webhook_secrets(&mut incoming.outbound_webhooks, &existing.outbound_webhooks);
    PreparedConfigSecrets {
        config: incoming,
        pending_plaintext_password,
    }
}

#[cfg(test)]
pub(in crate::api) fn merge_preserved_config_secrets(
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
        return Err(format!("{} 包含非法控制字符", field));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| format!("{} 必须是有效的 http:// 或 https:// URL", field))?;
    match parsed.scheme() {
        "http" | "https" => {}
        scheme => {
            return Err(format!(
                "{} 使用了不支持的 URL 协议 '{}'（仅支持 http 和 https）",
                field, scheme
            ));
        }
    }
    if parsed
        .host_str()
        .map(|h| h.trim().is_empty())
        .unwrap_or(true)
    {
        return Err(format!("{} 必须包含有效的主机名", field));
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

pub(in crate::api) fn validate_safe_path_no_traversal(
    field: &str,
    raw: &str,
    allow_empty: bool,
) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        if allow_empty {
            return Ok(());
        }
        return Err(format!("{} 不能为空", field));
    }
    if trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
        return Err(format!("{} 包含非法控制字符", field));
    }
    let normalized = trimmed.replace('\\', "/");
    for comp in Path::new(&normalized).components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err(format!("{} 不能包含 '..' 路径遍历", field));
        }
    }
    Ok(())
}

pub(in crate::api) fn validate_strm_base_url_optional(
    field: &str,
    raw: &str,
) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Ok(());
    }
    if raw.contains('\0') || raw.chars().any(|c| c.is_control()) {
        return Err(format!("{} 包含非法控制字符", field));
    }
    Ok(())
}

fn validate_gd_webhook_path(raw: &str) -> Result<(), String> {
    if !raw.starts_with('/') {
        return Err("server.gd_webhook_path 必须以 '/' 开头".to_string());
    }
    if raw.contains('\0') || raw.chars().any(|c| c.is_control()) {
        return Err("server.gd_webhook_path 包含非法控制字符".to_string());
    }
    if raw.chars().any(|c| c.is_whitespace()) {
        return Err("server.gd_webhook_path 不能包含空白字符".to_string());
    }
    if raw.contains('?') || raw.contains('#') {
        return Err("server.gd_webhook_path 不能包含 '?' 或 '#'".to_string());
    }
    if raw.contains('\\') {
        return Err("server.gd_webhook_path 不能包含反斜杠".to_string());
    }
    if raw.contains('%') {
        return Err("server.gd_webhook_path 不能包含百分号编码序列".to_string());
    }
    let rest = &raw[1..];
    if rest.is_empty() {
        return Err("server.gd_webhook_path 必须至少包含一个路径段".to_string());
    }
    let mut first_seg = None;
    for seg in rest.split('/') {
        if seg.is_empty() {
            return Err("server.gd_webhook_path 不能包含空路径段".to_string());
        }
        if seg == "." || seg == ".." {
            return Err("server.gd_webhook_path 不能包含 '.' 或 '..' 路径段".to_string());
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
                "server.gd_webhook_path 不能使用保留前缀 '/{}'",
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
        .map_err(|_| "server.oauth_redirect_uri 必须是有效的 http(s) URL".to_string())?;
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("server.oauth_redirect_uri 不能包含 '?' 或 '#'".to_string());
    }
    Ok(())
}

fn validate_core_and_logging_config(cfg: &AppConfig) -> Result<(), String> {
    if cfg.auth.username.trim().is_empty() {
        return Err("auth.username 不能为空".to_string());
    }
    validate_gd_webhook_path(&cfg.server.gd_webhook_path)?;
    if !cfg.google.qps_limit.is_finite()
        || cfg.google.qps_limit < 0.1
        || cfg.google.qps_limit > 1000.0
    {
        return Err("google.qps_limit 必须在 0.1 到 1000.0 之间".to_string());
    }
    if cfg.google.list_delay_ms > 60_000 {
        return Err("google.list_delay_ms 不能超过 60000".to_string());
    }
    if cfg.server.debounce_seconds > 86_400 {
        return Err("server.debounce_seconds 不能超过 86400".to_string());
    }
    if cfg.server.rclone_wait_seconds > 3_600 {
        return Err("server.rclone_wait_seconds 不能超过 3600".to_string());
    }
    if cfg.server.fallback_poll_minutes > 43_200 {
        return Err("server.fallback_poll_minutes 不能超过 43200".to_string());
    }
    if cfg.logging.log_max_size_mb > 10_240
        || (cfg.logging.log_save_enabled && cfg.logging.log_max_size_mb == 0)
    {
        return Err("启用日志保存时，logging.log_max_size_mb 必须在 1 到 10240 之间".to_string());
    }
    if cfg.logging.retention_days > 3_650
        || (cfg.logging.cleanup_enabled && cfg.logging.retention_days == 0)
    {
        return Err("启用日志清理时，logging.retention_days 必须在 1 到 3650 之间".to_string());
    }
    crate::logging::try_env_filter_from_log_level(&cfg.logging.log_level)?;
    let cleanup_cron = cfg.logging.cleanup_cron.trim();
    if cfg.logging.cleanup_enabled || !cleanup_cron.is_empty() {
        crate::workflow::validate_cron_expr(cleanup_cron)
            .map_err(|e| format!("日志清理 Cron 表达式无效: {}", e))?;
    }
    if cfg.strm_defaults.default_min_video_size_mb > 1_048_576 {
        return Err("strm_defaults.default_min_video_size_mb 不能超过 1048576".to_string());
    }
    Ok(())
}

fn validate_urls_and_integrations_config(cfg: &AppConfig) -> Result<(), String> {
    let outbound_policy = crate::outbound::OutboundPolicy::from_config_and_env(
        cfg.server.block_private_outbound,
        &cfg.server.outbound_allowlist,
    );
    validate_http_url_optional("server.public_url", &cfg.server.public_url)?;
    if cfg.server.restrict_to_domain && cfg.server.public_url.trim().is_empty() {
        return Err(
            "启用 server.restrict_to_domain 时，server.public_url 必须配置有效的 http(s) 主机地址"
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
        return Err("moviepilot.timeout_seconds 必须在 1 到 15 之间".to_string());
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
    Ok(())
}

fn validate_local_paths_config(cfg: &AppConfig) -> Result<(), String> {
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

pub(in crate::api) fn validate_app_config(cfg: &AppConfig) -> Result<(), String> {
    validate_core_and_logging_config(cfg)?;
    validate_urls_and_integrations_config(cfg)?;
    validate_local_paths_config(cfg)
}

fn merge_field<T: PartialEq>(live: &mut T, candidate: T, snapshot: &T) {
    if &candidate != snapshot {
        *live = candidate;
    }
}

fn merge_auth_diff(
    live: &mut AuthConfig,
    prep: AuthConfig,
    existing: &AuthConfig,
    raw_token: String,
    hashed_new_password: Option<String>,
) -> bool {
    let live_before = live.clone();
    let enabled_changed = prep.enabled != existing.enabled;
    let username_changed = prep.username != existing.username;
    let password_changed = hashed_new_password.is_some();
    let api_token_explicitly_set = !raw_token.trim().is_empty() && raw_token != existing.api_token;

    if enabled_changed {
        live.enabled = prep.enabled;
    }
    if username_changed {
        live.username = prep.username;
    }
    if let Some(hashed) = hashed_new_password {
        live.password = hashed;
    }
    let should_rotate_token = (enabled_changed && !live_before.enabled && live.enabled)
        || username_changed
        || password_changed;
    if should_rotate_token {
        if raw_token.trim().is_empty()
            || raw_token == existing.api_token
            || raw_token == live_before.api_token
        {
            live.api_token = Uuid::new_v4().to_string();
        } else {
            live.api_token = raw_token;
        }
    } else if api_token_explicitly_set {
        live.api_token = raw_token;
    } else if live.api_token.trim().is_empty() {
        live.api_token = Uuid::new_v4().to_string();
    }

    live.api_token != live_before.api_token
        || live.password != live_before.password
        || live.username != live_before.username
        || (!live_before.enabled && live.enabled)
}

fn merge_server_diff(
    live: &mut ServerConfig,
    prep: ServerConfig,
    existing: &ServerConfig,
    raw: &ServerConfig,
) {
    merge_field(&mut live.public_url, prep.public_url, &existing.public_url);
    merge_field(
        &mut live.oauth_redirect_uri,
        prep.oauth_redirect_uri,
        &existing.oauth_redirect_uri,
    );
    merge_field(
        &mut live.gd_webhook_path,
        prep.gd_webhook_path,
        &existing.gd_webhook_path,
    );
    if !raw.gd_webhook_secret.trim().is_empty()
        && prep.gd_webhook_secret != existing.gd_webhook_secret
    {
        live.gd_webhook_secret = raw.gd_webhook_secret.clone();
    }
    if live.gd_webhook_secret.trim().is_empty() {
        live.gd_webhook_secret = Uuid::new_v4().simple().to_string();
    }
    merge_field(
        &mut live.restrict_to_domain,
        prep.restrict_to_domain,
        &existing.restrict_to_domain,
    );
    merge_field(
        &mut live.ssl_enabled,
        prep.ssl_enabled,
        &existing.ssl_enabled,
    );
    merge_field(
        &mut live.ssl_cert_path,
        prep.ssl_cert_path,
        &existing.ssl_cert_path,
    );
    merge_field(
        &mut live.ssl_key_path,
        prep.ssl_key_path,
        &existing.ssl_key_path,
    );
    merge_field(
        &mut live.debounce_seconds,
        prep.debounce_seconds,
        &existing.debounce_seconds,
    );
    merge_field(
        &mut live.rclone_wait_seconds,
        prep.rclone_wait_seconds,
        &existing.rclone_wait_seconds,
    );
    merge_field(
        &mut live.fallback_poll_minutes,
        prep.fallback_poll_minutes,
        &existing.fallback_poll_minutes,
    );
    merge_field(
        &mut live.metrics_enabled,
        prep.metrics_enabled,
        &existing.metrics_enabled,
    );
    if !raw.metrics_token.trim().is_empty() && prep.metrics_token != existing.metrics_token {
        live.metrics_token = raw.metrics_token.clone();
    }
    merge_field(
        &mut live.metrics_loopback_only,
        prep.metrics_loopback_only,
        &existing.metrics_loopback_only,
    );
    merge_field(
        &mut live.block_private_outbound,
        prep.block_private_outbound,
        &existing.block_private_outbound,
    );
    merge_field(
        &mut live.outbound_allowlist,
        prep.outbound_allowlist,
        &existing.outbound_allowlist,
    );
    merge_field(&mut live.brand_icon, prep.brand_icon, &existing.brand_icon);
}

fn merge_google_and_logging_diff(
    live: &mut AppConfig,
    prep_google: GoogleGlobalConfig,
    prep_logging: LoggingConfig,
    existing: &AppConfig,
    raw_google: &GoogleGlobalConfig,
) {
    if raw_google.proxy_url.trim().is_empty() {
        if !existing.google.proxy_url.trim().is_empty() {
            live.google.proxy_url.clear();
        }
    } else if prep_google.proxy_url != existing.google.proxy_url {
        live.google.proxy_url =
            merge_preserved_proxy_url(&raw_google.proxy_url, &live.google.proxy_url);
    }
    if prep_google.qps_limit.to_bits() != existing.google.qps_limit.to_bits() {
        live.google.qps_limit = prep_google.qps_limit;
    }
    merge_field(
        &mut live.google.list_delay_ms,
        prep_google.list_delay_ms,
        &existing.google.list_delay_ms,
    );
    merge_field(
        &mut live.google.personal_drive_alias,
        prep_google.personal_drive_alias,
        &existing.google.personal_drive_alias,
    );

    // Field-level merge preserves concurrent set_log_level updates.
    merge_field(
        &mut live.logging.log_level,
        prep_logging.log_level,
        &existing.logging.log_level,
    );
    merge_field(
        &mut live.logging.log_save_enabled,
        prep_logging.log_save_enabled,
        &existing.logging.log_save_enabled,
    );
    merge_field(
        &mut live.logging.log_dir,
        prep_logging.log_dir,
        &existing.logging.log_dir,
    );
    merge_field(
        &mut live.logging.log_max_size_mb,
        prep_logging.log_max_size_mb,
        &existing.logging.log_max_size_mb,
    );
    merge_field(
        &mut live.logging.cleanup_enabled,
        prep_logging.cleanup_enabled,
        &existing.logging.cleanup_enabled,
    );
    merge_field(
        &mut live.logging.retention_days,
        prep_logging.retention_days,
        &existing.logging.retention_days,
    );
    merge_field(
        &mut live.logging.cleanup_cron,
        prep_logging.cleanup_cron,
        &existing.logging.cleanup_cron,
    );
}

fn merge_telegram_diff(
    live: &mut TelegramChannelConfig,
    prep: TelegramChannelConfig,
    existing: &TelegramChannelConfig,
    raw: &TelegramChannelConfig,
) {
    let prev_live_tg_base = live.api_base_url.clone();
    let tg_base_changed = prep.api_base_url != existing.api_base_url;
    merge_field(&mut live.enabled, prep.enabled, &existing.enabled);
    merge_field(&mut live.chat_id, prep.chat_id, &existing.chat_id);
    merge_field(
        &mut live.user_whitelist,
        prep.user_whitelist,
        &existing.user_whitelist,
    );
    merge_field(
        &mut live.use_google_proxy,
        prep.use_google_proxy,
        &existing.use_google_proxy,
    );
    merge_field(
        &mut live.notify_realtime_strm,
        prep.notify_realtime_strm,
        &existing.notify_realtime_strm,
    );
    merge_field(
        &mut live.notify_sync_task,
        prep.notify_sync_task,
        &existing.notify_sync_task,
    );
    merge_field(
        &mut live.notify_circuit_breaker,
        prep.notify_circuit_breaker,
        &existing.notify_circuit_breaker,
    );
    merge_field(
        &mut live.notify_emby_event,
        prep.notify_emby_event,
        &existing.notify_emby_event,
    );
    merge_field(
        &mut live.filter_words,
        prep.filter_words,
        &existing.filter_words,
    );
    if tg_base_changed {
        live.api_base_url = prep.api_base_url;
    }
    let tg_origin_changed =
        tg_base_changed && !telegram_origin_matches(&live.api_base_url, &prev_live_tg_base);
    if !raw.bot_token.trim().is_empty()
        && (prep.bot_token != existing.bot_token || tg_origin_changed)
    {
        live.bot_token = raw.bot_token.clone();
    } else if tg_origin_changed {
        live.bot_token.clear();
    }
    merge_field(
        &mut live.message_thread_id,
        prep.message_thread_id,
        &existing.message_thread_id,
    );
    merge_field(
        &mut live.disable_notification,
        prep.disable_notification,
        &existing.disable_notification,
    );
    merge_field(
        &mut live.protect_content,
        prep.protect_content,
        &existing.protect_content,
    );
    merge_field(
        &mut live.enable_inline_buttons,
        prep.enable_inline_buttons,
        &existing.enable_inline_buttons,
    );
    merge_field(&mut live.parse_mode, prep.parse_mode, &existing.parse_mode);
    merge_field(
        &mut live.template_preset,
        prep.template_preset,
        &existing.template_preset,
    );
    merge_field(
        &mut live.emby_poster_style,
        prep.emby_poster_style,
        &existing.emby_poster_style,
    );
    if raw.clear_tmdb_api_key {
        live.tmdb_api_key.clear();
    } else if !raw.tmdb_api_key.trim().is_empty() && prep.tmdb_api_key != existing.tmdb_api_key {
        live.tmdb_api_key = raw.tmdb_api_key.clone();
    }
    live.clear_tmdb_api_key = false;
    merge_field(
        &mut live.custom_templates,
        prep.custom_templates,
        &existing.custom_templates,
    );
    merge_field(
        &mut live.custom_rich_templates,
        prep.custom_rich_templates,
        &existing.custom_rich_templates,
    );
    merge_field(
        &mut live.custom_inline_buttons,
        prep.custom_inline_buttons,
        &existing.custom_inline_buttons,
    );
    merge_field(
        &mut live.saved_templates,
        prep.saved_templates,
        &existing.saved_templates,
    );
    merge_field(
        &mut live.active_template_ids,
        prep.active_template_ids,
        &existing.active_template_ids,
    );
    merge_field(
        &mut live.emby_aggregate_window_secs,
        prep.emby_aggregate_window_secs,
        &existing.emby_aggregate_window_secs,
    );
    merge_field(
        &mut live.category_routes,
        prep.category_routes,
        &existing.category_routes,
    );
}

fn merge_wechat_and_custom_notify_diff(
    live: &mut AppConfig,
    prep_wechat: WeChatChannelConfig,
    prep_custom_notify: CustomMessageNotifyConfig,
    existing: &AppConfig,
    raw_wechat: &WeChatChannelConfig,
    raw_custom_notify: CustomMessageNotifyConfig,
) {
    let prev_live_wc_proxy = live.wechat.proxy_url.clone();
    let wc_proxy_changed = prep_wechat.proxy_url != existing.wechat.proxy_url;
    merge_field(
        &mut live.wechat.enabled,
        prep_wechat.enabled,
        &existing.wechat.enabled,
    );
    merge_field(
        &mut live.wechat.mode,
        prep_wechat.mode,
        &existing.wechat.mode,
    );
    merge_field(
        &mut live.wechat.corpid,
        prep_wechat.corpid,
        &existing.wechat.corpid,
    );
    merge_field(
        &mut live.wechat.agentid,
        prep_wechat.agentid,
        &existing.wechat.agentid,
    );
    merge_field(
        &mut live.wechat.touser,
        prep_wechat.touser,
        &existing.wechat.touser,
    );
    if wc_proxy_changed {
        live.wechat.proxy_url = prep_wechat.proxy_url;
    }
    let wc_origin_changed =
        wc_proxy_changed && !wechat_origin_matches(&live.wechat.proxy_url, &prev_live_wc_proxy);
    if !raw_wechat.appsecret.trim().is_empty()
        && (prep_wechat.appsecret != existing.wechat.appsecret || wc_origin_changed)
    {
        live.wechat.appsecret = raw_wechat.appsecret.clone();
    } else if wc_origin_changed {
        live.wechat.appsecret.clear();
    }
    if !raw_wechat.bot_webhook_key.trim().is_empty()
        && (prep_wechat.bot_webhook_key != existing.wechat.bot_webhook_key || wc_origin_changed)
    {
        live.wechat.bot_webhook_key = raw_wechat.bot_webhook_key.clone();
    } else if wc_origin_changed {
        live.wechat.bot_webhook_key.clear();
    }
    merge_field(
        &mut live.wechat.notify_realtime_strm,
        prep_wechat.notify_realtime_strm,
        &existing.wechat.notify_realtime_strm,
    );
    merge_field(
        &mut live.wechat.notify_sync_task,
        prep_wechat.notify_sync_task,
        &existing.wechat.notify_sync_task,
    );
    merge_field(
        &mut live.wechat.notify_circuit_breaker,
        prep_wechat.notify_circuit_breaker,
        &existing.wechat.notify_circuit_breaker,
    );
    merge_field(
        &mut live.wechat.notify_emby_event,
        prep_wechat.notify_emby_event,
        &existing.wechat.notify_emby_event,
    );
    merge_field(
        &mut live.wechat.filter_words,
        prep_wechat.filter_words,
        &existing.wechat.filter_words,
    );
    merge_field(
        &mut live.wechat.msg_type,
        prep_wechat.msg_type,
        &existing.wechat.msg_type,
    );
    merge_field(
        &mut live.wechat.default_pic_url,
        prep_wechat.default_pic_url,
        &existing.wechat.default_pic_url,
    );
    merge_field(
        &mut live.wechat.default_link_url,
        prep_wechat.default_link_url,
        &existing.wechat.default_link_url,
    );

    let prev_live_cn_url = live.custom_notify.url.clone();
    let cn_url_changed = prep_custom_notify.url != existing.custom_notify.url;
    merge_field(
        &mut live.custom_notify.enabled,
        prep_custom_notify.enabled,
        &existing.custom_notify.enabled,
    );
    merge_field(
        &mut live.custom_notify.name,
        prep_custom_notify.name,
        &existing.custom_notify.name,
    );
    merge_field(
        &mut live.custom_notify.method,
        prep_custom_notify.method,
        &existing.custom_notify.method,
    );
    if cn_url_changed {
        live.custom_notify.url = prep_custom_notify.url;
    }
    if prep_custom_notify.headers != existing.custom_notify.headers || cn_url_changed {
        let mut next_headers = raw_custom_notify.headers;
        if target_origin_matches(&live.custom_notify.url, &prev_live_cn_url) {
            merge_preserved_headers(&mut next_headers, &live.custom_notify.headers);
        }
        live.custom_notify.headers = next_headers;
    }
    merge_field(
        &mut live.custom_notify.body_template,
        prep_custom_notify.body_template,
        &existing.custom_notify.body_template,
    );
}

fn merge_integrations_and_webhooks_diff(
    live: &mut AppConfig,
    prepared: &mut AppConfig,
    existing: &AppConfig,
    raw_incoming: &mut AppConfig,
) {
    merge_field(
        &mut live.rclone_shared_mappings,
        std::mem::take(&mut prepared.rclone_shared_mappings),
        &existing.rclone_shared_mappings,
    );
    if prepared.rclone_targets != existing.rclone_targets
        || raw_incoming.rclone_targets.iter().any(|r| r.clear_password)
    {
        let mut next = std::mem::take(&mut raw_incoming.rclone_targets);
        preserve_rclone_target_secrets(&mut next, &live.rclone_targets);
        live.rclone_targets = next;
    }
    if prepared.alist_targets != existing.alist_targets {
        let mut next = std::mem::take(&mut raw_incoming.alist_targets);
        preserve_alist_target_secrets(&mut next, &live.alist_targets);
        live.alist_targets = next;
    }
    if prepared.emby_servers != existing.emby_servers {
        let mut next = std::mem::take(&mut raw_incoming.emby_servers);
        preserve_emby_server_secrets(&mut next, &live.emby_servers);
        live.emby_servers = next;
    }
    if !raw_incoming.emby_webhook.callback_secret.trim().is_empty()
        && prepared.emby_webhook.callback_secret != existing.emby_webhook.callback_secret
    {
        live.emby_webhook.callback_secret =
            std::mem::take(&mut raw_incoming.emby_webhook.callback_secret);
    }
    if live.emby_webhook.callback_secret.trim().is_empty() {
        live.emby_webhook.callback_secret = Uuid::new_v4().simple().to_string();
    }
    merge_field(
        &mut live.emby_webhook.push_library_new_to_notify,
        prepared.emby_webhook.push_library_new_to_notify,
        &existing.emby_webhook.push_library_new_to_notify,
    );
    merge_field(
        &mut live.emby_webhook.sync_delete_enabled,
        prepared.emby_webhook.sync_delete_enabled,
        &existing.emby_webhook.sync_delete_enabled,
    );
    merge_field(
        &mut live.emby_webhook.sync_delete_exclude_dirs,
        std::mem::take(&mut prepared.emby_webhook.sync_delete_exclude_dirs),
        &existing.emby_webhook.sync_delete_exclude_dirs,
    );

    let prev_live_mp_host = live.moviepilot.host.clone();
    let mp_host_changed = prepared.moviepilot.host != existing.moviepilot.host;
    merge_field(
        &mut live.moviepilot.enabled,
        prepared.moviepilot.enabled,
        &existing.moviepilot.enabled,
    );
    if mp_host_changed {
        live.moviepilot.host = std::mem::take(&mut prepared.moviepilot.host);
    }
    let mp_origin_changed =
        mp_host_changed && !target_origin_matches(&live.moviepilot.host, &prev_live_mp_host);
    if raw_incoming.moviepilot.clear_api_key {
        live.moviepilot.api_key.clear();
    } else if !raw_incoming.moviepilot.api_key.trim().is_empty()
        && (prepared.moviepilot.api_key != existing.moviepilot.api_key || mp_origin_changed)
    {
        live.moviepilot.api_key = std::mem::take(&mut raw_incoming.moviepilot.api_key);
    } else if mp_origin_changed {
        live.moviepilot.api_key.clear();
    }
    live.moviepilot.clear_api_key = false;
    merge_field(
        &mut live.moviepilot.movie_rename_format,
        std::mem::take(&mut prepared.moviepilot.movie_rename_format),
        &existing.moviepilot.movie_rename_format,
    );
    merge_field(
        &mut live.moviepilot.tv_rename_format,
        std::mem::take(&mut prepared.moviepilot.tv_rename_format),
        &existing.moviepilot.tv_rename_format,
    );
    merge_field(
        &mut live.moviepilot.enable_recognize_fallback,
        prepared.moviepilot.enable_recognize_fallback,
        &existing.moviepilot.enable_recognize_fallback,
    );
    merge_field(
        &mut live.moviepilot.timeout_seconds,
        prepared.moviepilot.timeout_seconds,
        &existing.moviepilot.timeout_seconds,
    );

    if prepared.outbound_webhooks != existing.outbound_webhooks
        || raw_incoming
            .outbound_webhooks
            .iter()
            .any(|w| w.clear_secret)
    {
        let mut next = std::mem::take(&mut raw_incoming.outbound_webhooks);
        preserve_outbound_webhook_secrets(&mut next, &live.outbound_webhooks);
        live.outbound_webhooks = next;
    }
}

fn merge_strm_defaults_and_update_diff(
    live: &mut AppConfig,
    prep_strm_defaults: StrmDefaultsConfig,
    prep_update: UpdateConfig,
    existing: &AppConfig,
    raw_update: &UpdateConfig,
) {
    merge_field(
        &mut live.strm_defaults.default_strm_output_root,
        prep_strm_defaults.default_strm_output_root,
        &existing.strm_defaults.default_strm_output_root,
    );
    merge_field(
        &mut live.strm_defaults.default_strm_mode,
        prep_strm_defaults.default_strm_mode,
        &existing.strm_defaults.default_strm_mode,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_link_type,
        prep_strm_defaults.default_cloud_link_type,
        &existing.strm_defaults.default_cloud_link_type,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_base_url,
        prep_strm_defaults.default_cloud_base_url,
        &existing.strm_defaults.default_cloud_base_url,
    );
    merge_field(
        &mut live.strm_defaults.default_cloud_url_suffix,
        prep_strm_defaults.default_cloud_url_suffix,
        &existing.strm_defaults.default_cloud_url_suffix,
    );
    merge_field(
        &mut live.strm_defaults.default_strm_exts,
        prep_strm_defaults.default_strm_exts,
        &existing.strm_defaults.default_strm_exts,
    );
    merge_field(
        &mut live.strm_defaults.default_meta_exts,
        prep_strm_defaults.default_meta_exts,
        &existing.strm_defaults.default_meta_exts,
    );
    merge_field(
        &mut live.strm_defaults.default_upload_whitelist,
        prep_strm_defaults.default_upload_whitelist,
        &existing.strm_defaults.default_upload_whitelist,
    );
    merge_field(
        &mut live.strm_defaults.default_exclude_keywords,
        prep_strm_defaults.default_exclude_keywords,
        &existing.strm_defaults.default_exclude_keywords,
    );
    merge_field(
        &mut live.strm_defaults.default_min_video_size_mb,
        prep_strm_defaults.default_min_video_size_mb,
        &existing.strm_defaults.default_min_video_size_mb,
    );
    merge_field(
        &mut live.strm_defaults.default_max_meta_size_mb,
        prep_strm_defaults.default_max_meta_size_mb,
        &existing.strm_defaults.default_max_meta_size_mb,
    );
    merge_field(
        &mut live.strm_defaults.default_oversized_meta_approval_enabled,
        prep_strm_defaults.default_oversized_meta_approval_enabled,
        &existing
            .strm_defaults
            .default_oversized_meta_approval_enabled,
    );
    merge_field(
        &mut live.strm_defaults.default_circuit_breaker_enabled,
        prep_strm_defaults.default_circuit_breaker_enabled,
        &existing.strm_defaults.default_circuit_breaker_enabled,
    );

    let prev_live_wt_url = live.update.watchtower_url.clone();
    let wt_url_changed = prep_update.watchtower_url != existing.update.watchtower_url;
    merge_field(
        &mut live.update.channel,
        prep_update.channel,
        &existing.update.channel,
    );
    merge_field(
        &mut live.update.auto_check_enabled,
        prep_update.auto_check_enabled,
        &existing.update.auto_check_enabled,
    );
    merge_field(
        &mut live.update.check_interval_hours,
        prep_update.check_interval_hours,
        &existing.update.check_interval_hours,
    );
    merge_field(
        &mut live.update.auto_update_enabled,
        prep_update.auto_update_enabled,
        &existing.update.auto_update_enabled,
    );
    merge_field(
        &mut live.update.notify_on_new_version,
        prep_update.notify_on_new_version,
        &existing.update.notify_on_new_version,
    );
    if wt_url_changed {
        live.update.watchtower_url = prep_update.watchtower_url;
    }
    let wt_origin_changed =
        wt_url_changed && !target_origin_matches(&live.update.watchtower_url, &prev_live_wt_url);
    if raw_update.clear_watchtower_token {
        live.update.watchtower_token.clear();
    } else if !raw_update.watchtower_token.trim().is_empty()
        && (prep_update.watchtower_token != existing.update.watchtower_token || wt_origin_changed)
    {
        live.update.watchtower_token = raw_update.watchtower_token.clone();
    } else if wt_origin_changed {
        live.update.watchtower_token.clear();
    }
    live.update.clear_watchtower_token = false;
}

fn merge_config_diff(
    live: &mut AppConfig,
    mut prepared: AppConfig,
    existing: &AppConfig,
    mut raw_incoming: AppConfig,
    hashed_new_password: Option<String>,
) -> bool {
    let auth_changed = merge_auth_diff(
        &mut live.auth,
        std::mem::take(&mut prepared.auth),
        &existing.auth,
        std::mem::take(&mut raw_incoming.auth.api_token),
        hashed_new_password,
    );
    merge_server_diff(
        &mut live.server,
        std::mem::take(&mut prepared.server),
        &existing.server,
        &raw_incoming.server,
    );
    merge_google_and_logging_diff(
        live,
        std::mem::take(&mut prepared.google),
        std::mem::take(&mut prepared.logging),
        existing,
        &raw_incoming.google,
    );
    merge_field(
        &mut live.mount_checks,
        std::mem::take(&mut prepared.mount_checks),
        &existing.mount_checks,
    );
    merge_telegram_diff(
        &mut live.telegram,
        std::mem::take(&mut prepared.telegram),
        &existing.telegram,
        &raw_incoming.telegram,
    );
    merge_wechat_and_custom_notify_diff(
        live,
        std::mem::take(&mut prepared.wechat),
        std::mem::take(&mut prepared.custom_notify),
        existing,
        &raw_incoming.wechat,
        std::mem::take(&mut raw_incoming.custom_notify),
    );
    merge_integrations_and_webhooks_diff(live, &mut prepared, existing, &mut raw_incoming);
    merge_strm_defaults_and_update_diff(
        live,
        std::mem::take(&mut prepared.strm_defaults),
        std::mem::take(&mut prepared.update),
        existing,
        &raw_incoming.update,
    );
    auth_changed
}

fn check_removed_mount_checks_bound_tasks(
    prev_rules: &[CloudStatusRule],
    next_rules: &[CloudStatusRule],
    tasks: &[SyncTask],
) -> Result<(), String> {
    let next_ids: std::collections::HashSet<&str> = next_rules
        .iter()
        .map(|r| r.id.trim())
        .filter(|id| !id.is_empty())
        .collect();

    let mut conflicts: Vec<String> = Vec::new();
    for rule in prev_rules {
        let rule_id = rule.id.trim();
        if rule_id.is_empty() || next_ids.contains(rule_id) {
            continue;
        }
        let bound_tasks: Vec<String> = tasks
            .iter()
            .filter(|t| t.mount_check_group_id.trim() == rule_id)
            .map(|t| {
                let name = t.name.trim();
                if name.is_empty() {
                    t.id.clone()
                } else {
                    name.to_string()
                }
            })
            .collect();
        if !bound_tasks.is_empty() {
            let rule_label = if rule.name.trim().is_empty() {
                rule_id
            } else {
                rule.name.trim()
            };
            conflicts.push(format!(
                "掉盘检测规则「{}」仍被以下同步任务绑定：{}",
                rule_label,
                bound_tasks.join("、")
            ));
        }
    }

    if conflicts.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "无法删除已绑定的掉盘检测规则，请先在同步任务中解除绑定后再删除：{}",
            conflicts.join("；")
        ))
    }
}

async fn hash_pending_password_if_needed(
    st: &ApiState,
    pending_plaintext_password: Option<String>,
) -> Result<Option<String>, ServiceError> {
    let Some(raw_password) = pending_plaintext_password else {
        return Ok(None);
    };
    let permit = std::sync::Arc::clone(&st.login_verify_semaphore)
        .try_acquire_owned()
        .map_err(|_| ServiceError::TooManyRequests("密码加密处理繁忙，请稍后重试".to_string()))?;
    let hashed = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hash_password(&raw_password)
    })
    .await
    .map_err(|join_err| internal_service_err(format!("密码加密任务异常: {}", join_err)))?;
    Ok(Some(hashed))
}

fn collect_mount_sign_files_to_probe(
    st: &ApiState,
    cfg: &AppConfig,
    existing: &AppConfig,
) -> Result<(filemanager::MountSignFilePolicy, Vec<String>), ServiceError> {
    let mount_policy = filemanager::MountSignFilePolicy::from_coordinator(&st.coord);
    let mut mount_sign_files_to_probe: Vec<String> = Vec::new();
    for rule in &cfg.mount_checks {
        let sign_file = rule.sign_file.trim();
        if sign_file.is_empty() {
            continue;
        }
        filemanager::validate_mount_sign_file_lexical(&mount_policy, sign_file)
            .map_err(fm_service_err)?;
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
    Ok((mount_policy, mount_sign_files_to_probe))
}

async fn validate_config_blocking_fs_paths(
    st: &ApiState,
    cfg: &AppConfig,
    existing: &AppConfig,
    restore: bool,
    mount_policy: filemanager::MountSignFilePolicy,
    mount_sign_files_to_probe: Vec<String>,
) -> Result<Result<PathBuf, String>, ServiceError> {
    let fm_roots: Vec<String> = if restore {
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
    if !needs_blocking_fs {
        return Ok(
            filemanager::validate_log_dir(&st.coord, &raw_log_dir).map_err(|e| e.to_string())
        );
    }

    let sem = std::sync::Arc::clone(&st.blocking_fs_semaphore);
    let coord_bg = st.coord.clone();
    let validation_res = tokio::time::timeout(std::time::Duration::from_secs(12), async move {
        let fs_permit = sem
            .acquire_owned()
            .await
            .map_err(|_| ServiceError::ServiceUnavailable("文件系统并发队列已关闭".to_string()))?;
        match tokio::task::spawn_blocking(move || -> anyhow::Result<Result<PathBuf, String>> {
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
                    let p = Path::new(&new_default_strm);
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
                    let p = Path::new(&new_log_dir);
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
                filemanager::validate_log_dir(&coord_bg, &raw_log_dir).map_err(|e| e.to_string())
            };
            for sf in &mount_sign_files_to_probe {
                filemanager::validate_mount_sign_file_with_policy(&mount_policy, sf)?;
            }
            Ok(validated_log)
        })
        .await
        {
            Ok(Ok(validated_log)) => Ok(validated_log),
            Ok(Err(e)) => Err(fm_service_err(e)),
            Err(join_err) => Err(internal_service_err(format!(
                "系统路径与挂载标志文件校验任务异常: {}",
                join_err
            ))),
        }
    })
    .await;

    match validation_res {
        Ok(Ok(validated_log)) => Ok(validated_log),
        Ok(Err(err)) => Err(err),
        Err(_) => Err(ServiceError::BadRequest(
            "路径或挂载标志文件校验超时（12s，疑似挂载卡死）".to_string(),
        )),
    }
}

struct CommitConfigInput {
    cfg: AppConfig,
    existing: AppConfig,
    raw_incoming: AppConfig,
    hashed_new_password: Option<String>,
    restore: bool,
    mount_checks_changed: bool,
}

struct CommittedConfigOutcome {
    saved_cfg: AppConfig,
    auth_changed: bool,
    commit_seq: u64,
    webhook_changed: bool,
}

async fn commit_config_update(
    st: &ApiState,
    input: CommitConfigInput,
) -> Result<CommittedConfigOutcome, ServiceError> {
    let CommitConfigInput {
        cfg,
        existing,
        raw_incoming,
        hashed_new_password,
        restore,
        mount_checks_changed,
    } = input;
    let coord_for_db = st.coord.clone();
    let webhook_grace = std::sync::Arc::clone(&st.webhook_grace);

    let (saved_cfg, commit_outcome) = st
        .coord
        .db
        .run_blocking_write(move |db| {
            let live_tasks = if !restore && mount_checks_changed {
                Some(db.list_tasks()?)
            } else {
                None
            };
            db.update_config_if_changed(move |live| {
                let prev_public_url = live.server.public_url.trim().to_string();
                let prev_webhook_path = live.server.gd_webhook_path.clone();
                let prev_webhook_secret = live.server.gd_webhook_secret.trim().to_string();
                let (candidate, auth_changed) = if !restore {
                    let mut candidate = live.clone();
                    let auth_changed = merge_config_diff(
                        &mut candidate,
                        cfg,
                        &existing,
                        raw_incoming,
                        hashed_new_password,
                    );
                    (candidate, auth_changed)
                } else {
                    let mut restored =
                        prepare_preserved_config_secrets(raw_incoming, live, false).config;
                    restored.server.brand_icon = normalize_brand_icon(&restored.server.brand_icon);
                    if let Some(hashed) = hashed_new_password {
                        restored.auth.password = hashed;
                    } else if restored.auth.password.is_empty() {
                        restored.auth.password = cfg.auth.password;
                    }
                    let auth_changed = restored.auth.api_token != live.auth.api_token
                        || restored.auth.password != live.auth.password
                        || restored.auth.username != live.auth.username
                        || (!live.auth.enabled && restored.auth.enabled);
                    (restored, auth_changed)
                };
                if let Err(msg) = validate_app_config(&candidate) {
                    return Ok((false, Err(ServiceError::BadRequest(msg))));
                }
                if let Some(tasks) = live_tasks.as_deref() {
                    if let Err(msg) = check_removed_mount_checks_bound_tasks(
                        &live.mount_checks,
                        &candidate.mount_checks,
                        tasks,
                    ) {
                        return Ok((false, Err(ServiceError::Conflict(msg))));
                    }
                }
                *live = candidate;
                let public_url_changed = live.server.public_url.trim() != prev_public_url;
                let path_changed = live.server.gd_webhook_path != prev_webhook_path;
                let secret_changed = live.server.gd_webhook_secret.trim() != prev_webhook_secret;
                let webhook_changed = public_url_changed || path_changed || secret_changed;
                if webhook_changed {
                    let prev_path = path_changed.then_some(prev_webhook_path);
                    let prev_secret = secret_changed
                        .then_some(prev_webhook_secret)
                        .filter(|s| !s.is_empty());
                    webhook_grace.lock().record_config_change(
                        prev_path,
                        prev_secret,
                        WEBHOOK_CONFIG_GRACE_WINDOW,
                    );
                }
                let commit_seq = coord_for_db.next_config_commit_seq();
                Ok((true, Ok((auth_changed, commit_seq, webhook_changed))))
            })
        })
        .await
        .map_err(internal_service_err)?;

    let (auth_changed, commit_seq, webhook_changed) = commit_outcome?;
    Ok(CommittedConfigOutcome {
        saved_cfg,
        auth_changed,
        commit_seq,
        webhook_changed,
    })
}

struct PreparedGdrivePolicy {
    proxy_url: String,
    qps_bits: u64,
    block_private: bool,
    allowlist: Vec<String>,
    prepared: crate::gdrive::PreparedGDriveReconfigure,
}

async fn apply_committed_config_runtime(
    st: &ApiState,
    committed: &CommittedConfigOutcome,
    prepared_gdrive: PreparedGdrivePolicy,
    validated_for_log_dir: &str,
    validated_log_dir: Result<PathBuf, String>,
) {
    let saved_cfg = &committed.saved_cfg;
    let final_gdrive = if saved_cfg.google.proxy_url.trim() == prepared_gdrive.proxy_url
        && saved_cfg.google.qps_limit.to_bits() == prepared_gdrive.qps_bits
        && saved_cfg.server.block_private_outbound == prepared_gdrive.block_private
        && saved_cfg.server.outbound_allowlist == prepared_gdrive.allowlist
    {
        Some(prepared_gdrive.prepared)
    } else {
        match st.coord.gdrive.prepare_reconfigure(
            &saved_cfg.google.proxy_url,
            saved_cfg.google.qps_limit,
            saved_cfg.server.block_private_outbound,
            &saved_cfg.server.outbound_allowlist,
        ) {
            Ok(prepared) => Some(prepared),
            Err(err) => {
                tracing::error!(
                    commit_seq = committed.commit_seq,
                    error = %err,
                    "Failed to prepare GoogleDriveHub reconfiguration for committed config; skipping gdrive reconfigure to avoid applying stale policy"
                );
                None
            }
        }
    };

    let final_validated_log_dir = if saved_cfg.logging.log_dir.trim() == validated_for_log_dir {
        validated_log_dir
    } else if saved_cfg.logging.log_dir.trim().is_empty() {
        filemanager::validate_log_dir(&st.coord, &saved_cfg.logging.log_dir)
            .map_err(|e| e.to_string())
    } else {
        let coord_for_log = st.coord.clone();
        let saved_log_dir = saved_cfg.logging.log_dir.clone();
        filemanager::run_blocking_fs(
            &st.coord,
            filemanager::BlockingFsTier::Interactive,
            "校验日志目录",
            move || filemanager::validate_log_dir(&coord_for_log, &saved_log_dir),
        )
        .await
        .map_err(|e| e.to_string())
    };

    st.coord.apply_committed_runtime_policies(
        committed.commit_seq,
        final_gdrive,
        saved_cfg.google.list_delay_ms,
        saved_cfg.server.block_private_outbound,
        &saved_cfg.server.outbound_allowlist,
        saved_cfg.logging.clone(),
        final_validated_log_dir,
    );
    if committed.auth_changed {
        st.auth_sessions.lock().clear();
    }
    if committed.webhook_changed && !st.is_shutting_down() {
        let _ = crate::engine::schedule_watch_reconciliation(&st.coord);
    }
    st.coord
        .emit_log("INFO", "Config", "系统配置与插件参数已保存生效");
}

pub(in crate::api) async fn put_config_service(
    st: &ApiState,
    incoming: AppConfig,
    restore: bool,
) -> Result<AppConfig, ServiceError> {
    let existing = st.coord.db.load_config().map_err(internal_service_err)?;
    let raw_incoming = incoming.clone();
    let prepared = prepare_preserved_config_secrets(incoming, &existing, !restore);
    let mut cfg = prepared.config;
    cfg.server.brand_icon = normalize_brand_icon(&cfg.server.brand_icon);
    validate_app_config(&cfg).map_err(ServiceError::BadRequest)?;

    let mount_checks_changed = cfg.mount_checks != existing.mount_checks;
    if !restore && mount_checks_changed {
        let tasks = st
            .coord
            .db
            .list_tasks()
            .await
            .map_err(internal_service_err)?;
        check_removed_mount_checks_bound_tasks(&existing.mount_checks, &cfg.mount_checks, &tasks)
            .map_err(ServiceError::Conflict)?;
    }

    let hashed_new_password =
        hash_pending_password_if_needed(st, prepared.pending_plaintext_password).await?;
    if let Some(ref hashed) = hashed_new_password {
        cfg.auth.password = hashed.clone();
    }

    let (mount_policy, mount_sign_files_to_probe) =
        collect_mount_sign_files_to_probe(st, &cfg, &existing)?;
    let validated_for_log_dir = cfg.logging.log_dir.trim().to_string();
    let validated_log_dir = validate_config_blocking_fs_paths(
        st,
        &cfg,
        &existing,
        restore,
        mount_policy,
        mount_sign_files_to_probe,
    )
    .await?;

    let prepared_gdrive = PreparedGdrivePolicy {
        proxy_url: cfg.google.proxy_url.trim().to_string(),
        qps_bits: cfg.google.qps_limit.to_bits(),
        block_private: cfg.server.block_private_outbound,
        allowlist: cfg.server.outbound_allowlist.clone(),
        prepared: st
            .coord
            .gdrive
            .prepare_reconfigure(
                &cfg.google.proxy_url,
                cfg.google.qps_limit,
                cfg.server.block_private_outbound,
                &cfg.server.outbound_allowlist,
            )
            .map_err(internal_service_err)?,
    };

    let committed = commit_config_update(
        st,
        CommitConfigInput {
            cfg,
            existing,
            raw_incoming,
            hashed_new_password,
            restore,
            mount_checks_changed,
        },
    )
    .await?;

    apply_committed_config_runtime(
        st,
        &committed,
        prepared_gdrive,
        &validated_for_log_dir,
        validated_log_dir,
    )
    .await;

    Ok(committed.saved_cfg)
}
