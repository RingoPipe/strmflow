use super::paths::{validate_gd_webhook_path, validate_safe_path_no_traversal};
use super::url::{
    validate_http_url_optional, validate_oauth_redirect_uri_optional, validate_proxy_url_optional,
    validate_strm_base_url_optional,
};
use crate::models::AppConfig;

pub(super) fn validate_core_and_logging_config(cfg: &AppConfig) -> Result<(), String> {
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
    if cfg.strm_defaults.default_max_meta_size_mb > 1_048_576 {
        return Err("strm_defaults.default_max_meta_size_mb 不能超过 1048576".to_string());
    }
    if cfg.health_monitor.mount_probe_interval_secs == 0
        || cfg.health_monitor.mount_probe_interval_secs > 86_400
    {
        return Err("health_monitor.mount_probe_interval_secs 必须在 1 到 86400 之间".to_string());
    }
    if cfg.health_monitor.alert_cooldown_secs > 86_400 {
        return Err("health_monitor.alert_cooldown_secs 不能超过 86400".to_string());
    }
    if !cfg.health_monitor.pool_healthy_ratio_threshold.is_finite()
        || !(0.0..=1.0).contains(&cfg.health_monitor.pool_healthy_ratio_threshold)
    {
        return Err(
            "health_monitor.pool_healthy_ratio_threshold 必须在 0.0 到 1.0 之间".to_string(),
        );
    }
    if cfg.health_monitor.watch_expiry_warn_hours > 720 {
        return Err("health_monitor.watch_expiry_warn_hours 不能超过 720".to_string());
    }
    Ok(())
}

pub(super) fn validate_urls_and_integrations_config(cfg: &AppConfig) -> Result<(), String> {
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
    validate_strm_base_url_optional(
        "strm_defaults.default_cloud_url_suffix",
        &cfg.strm_defaults.default_cloud_url_suffix,
    )?;
    validate_http_url_optional("telegram.api_base_url", &cfg.telegram.api_base_url)?;
    validate_http_url_optional("wechat.proxy_url", &cfg.wechat.proxy_url)?;
    validate_http_url_optional("wechat.default_pic_url", &cfg.wechat.default_pic_url)?;
    validate_http_url_optional("wechat.default_link_url", &cfg.wechat.default_link_url)?;
    validate_http_url_optional("custom_notify.url", &cfg.custom_notify.url)?;
    validate_http_url_optional("moviepilot.host", &cfg.moviepilot.host)?;
    validate_http_url_optional("update.watchtower_url", &cfg.update.watchtower_url)?;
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

pub(super) fn validate_local_paths_config(cfg: &AppConfig) -> Result<(), String> {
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
    validate_safe_path_no_traversal("server.ssl_cert_path", &cfg.server.ssl_cert_path, true)?;
    validate_safe_path_no_traversal("server.ssl_key_path", &cfg.server.ssl_key_path, true)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CloudStatusRule, EmbyServerConfig, FileManagerRoot};

    #[test]
    fn validate_core_and_logging_config_checks_numeric_and_string_boundaries() {
        let base = AppConfig::default();
        assert!(validate_core_and_logging_config(&base).is_ok());

        let mut c = base.clone();
        c.auth.username = "  ".into();
        assert!(validate_core_and_logging_config(&c).is_err());

        for bad_qps in [f64::NAN, f64::INFINITY, 0.05, 1000.1] {
            let mut c = base.clone();
            c.google.qps_limit = bad_qps;
            assert!(validate_core_and_logging_config(&c).is_err());
        }

        let mut c = base.clone();
        c.google.list_delay_ms = 60_001;
        assert!(validate_core_and_logging_config(&c).is_err());

        let mut c = base.clone();
        c.server.debounce_seconds = 86_401;
        assert!(validate_core_and_logging_config(&c).is_err());

        let mut c = base.clone();
        c.server.rclone_wait_seconds = 3_601;
        assert!(validate_core_and_logging_config(&c).is_err());

        let mut c = base.clone();
        c.server.fallback_poll_minutes = 43_201;
        assert!(validate_core_and_logging_config(&c).is_err());

        let mut c = base.clone();
        c.logging.log_save_enabled = true;
        c.logging.log_max_size_mb = 0;
        assert!(validate_core_and_logging_config(&c).is_err());

        let mut c = base.clone();
        c.logging.cleanup_enabled = true;
        c.logging.retention_days = 0;
        assert!(validate_core_and_logging_config(&c).is_err());

        let mut c = base.clone();
        c.logging.cleanup_enabled = true;
        c.logging.cleanup_cron = "not-a-cron".into();
        assert!(validate_core_and_logging_config(&c).is_err());

        let mut c = base.clone();
        c.strm_defaults.default_min_video_size_mb = 1_048_577;
        assert!(validate_core_and_logging_config(&c).is_err());

        let mut c = base.clone();
        c.strm_defaults.default_max_meta_size_mb = 1_048_577;
        assert!(validate_core_and_logging_config(&c).is_err());

        for bad_probe in [0, 86_401] {
            let mut c = base.clone();
            c.health_monitor.mount_probe_interval_secs = bad_probe;
            assert!(validate_core_and_logging_config(&c).is_err());
        }

        let mut c = base.clone();
        c.health_monitor.alert_cooldown_secs = 86_401;
        assert!(validate_core_and_logging_config(&c).is_err());

        for bad_ratio in [f64::NAN, -0.01, 1.01] {
            let mut c = base.clone();
            c.health_monitor.pool_healthy_ratio_threshold = bad_ratio;
            assert!(validate_core_and_logging_config(&c).is_err());
        }

        let mut c = base.clone();
        c.health_monitor.watch_expiry_warn_hours = 721;
        assert!(validate_core_and_logging_config(&c).is_err());
    }

    #[test]
    fn validate_urls_and_integrations_config_checks_domain_restriction_and_timeouts() {
        let base = AppConfig::default();
        assert!(validate_urls_and_integrations_config(&base).is_ok());

        let mut c = base.clone();
        c.server.restrict_to_domain = true;
        c.server.public_url.clear();
        assert!(validate_urls_and_integrations_config(&c).is_err());

        for bad_timeout in [0, 16] {
            let mut c = base.clone();
            c.moviepilot.timeout_seconds = bad_timeout;
            assert!(validate_urls_and_integrations_config(&c).is_err());
        }

        let mut c = base.clone();
        c.strm_defaults.default_cloud_url_suffix = "https://cdn.example.com/\r\n".into();
        assert!(validate_urls_and_integrations_config(&c).is_err());

        let mut c = base.clone();
        c.update.watchtower_url = "file:///etc/passwd".into();
        assert!(validate_urls_and_integrations_config(&c).is_err());

        let mut c = base.clone();
        c.update.watchtower_url = "http://watchtower.local:8080/v1/update".into();
        assert!(validate_urls_and_integrations_config(&c).is_ok());

        let mut c = base.clone();
        c.emby_servers.push(EmbyServerConfig {
            id: "e1".into(),
            name: "Emby".into(),
            server_type: crate::models::MediaServerType::Emby,
            enabled: true,
            host: "ftp://bad-emby".into(),
            public_host: String::new(),
            api_key: String::new(),
            time_delay: 1,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            sync_subtitles_via_strm_assistant: false,
            path_mappings: Vec::new(),
        });
        assert!(validate_urls_and_integrations_config(&c).is_err());
    }

    #[test]
    fn validate_local_paths_config_rejects_traversal_and_empty_fm_roots() {
        let base = AppConfig::default();
        assert!(validate_local_paths_config(&base).is_ok());

        let mut c = base.clone();
        c.mount_checks.push(CloudStatusRule {
            id: "r1".into(),
            name: "Mount".into(),
            enabled: true,
            sign_file: "/mnt/../secret".into(),
            sign_file_url: String::new(),
        });
        assert!(validate_local_paths_config(&c).is_err());

        let mut c = base.clone();
        c.file_manager_roots.push(FileManagerRoot {
            id: "r1".into(),
            name: "Root".into(),
            path: "   ".into(),
        });
        assert!(validate_local_paths_config(&c).is_err());

        let mut c = base.clone();
        c.server.ssl_cert_path = "/etc/ssl/../shadow".into();
        assert!(validate_local_paths_config(&c).is_err());

        let mut c = base.clone();
        c.server.ssl_key_path = "/etc/ssl/key\0.pem".into();
        assert!(validate_local_paths_config(&c).is_err());
    }
}
