use crate::models::*;
use std::path::Path;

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

pub(super) fn check_removed_mount_checks_bound_tasks(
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
