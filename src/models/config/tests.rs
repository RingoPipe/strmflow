use super::*;

#[test]
fn test_auth_config_default_is_enabled_with_random_salted_hash() {
    let a = AuthConfig::default();
    let b = AuthConfig::default();
    assert!(a.enabled);
    assert_eq!(a.username, "admin");
    assert!(is_password_hashed(&a.password));
    assert_ne!(a.password, "admin123");
    assert!(!verify_password("admin123", &a.password));
    assert!(!verify_password("", &a.password));
    assert_ne!(a.password, b.password);
    assert_ne!(a.api_token, b.api_token);
}

#[test]
fn test_password_hash_and_verify_salted_and_legacy() {
    let h1 = hash_password("MyStrongP@ss1");
    let h2 = hash_password("MyStrongP@ss1");
    assert!(is_password_hashed(&h1));
    assert_ne!(h1, h2, "each hash must use a fresh random salt");
    assert!(verify_password("MyStrongP@ss1", &h1));
    assert!(verify_password("MyStrongP@ss1", &h2));
    assert!(!verify_password("WrongPass", &h1));
    assert!(!verify_password("", &h1));
    assert!(!verify_password("MyStrongP@ss1", ""));
    assert!(!verify_password("MyStrongP@ss1", "pbkdf2_sha256$invalid"));

    // Existing installations with legacy plaintext password remain verifiable.
    assert!(verify_password("LegacyPlain123", "LegacyPlain123"));
    assert!(!verify_password("LegacyPlain124", "LegacyPlain123"));
    assert!(!verify_password("", ""));
}

#[test]
fn test_constant_time_eq() {
    assert!(constant_time_eq(b"secret-token", b"secret-token"));
    assert!(!constant_time_eq(b"secret-token", b"secret-tokeN"));
    assert!(!constant_time_eq(b"short", b"longer"));
    assert!(constant_time_eq(b"", b""));
}

#[test]
fn test_app_config_with_auth_preserves_auth_and_defaults() {
    let auth = AuthConfig {
        enabled: false,
        username: "custom-admin".to_string(),
        password: "precomputed-hash".to_string(),
        api_token: "custom-token".to_string(),
    };
    let cfg = AppConfig::with_auth(auth);
    assert!(!cfg.auth.enabled);
    assert_eq!(cfg.auth.username, "custom-admin");
    assert_eq!(cfg.auth.password, "precomputed-hash");
    assert_eq!(cfg.auth.api_token, "custom-token");
    assert_eq!(
        cfg.server.gd_webhook_path,
        ServerConfig::default().gd_webhook_path
    );
    assert_eq!(
        cfg.strm_defaults.default_strm_output_root,
        StrmDefaultsConfig::default().default_strm_output_root
    );
    assert!(cfg.mount_checks.is_empty());
    assert!(cfg.file_manager_roots.is_empty());
}

#[test]
fn test_pbkdf2_hmac_sha256_known_vectors() {
    let dk1 = pbkdf2_hmac_sha256(b"password", b"salt", 1);
    assert_eq!(
        dk1,
        [
            0x12, 0x0f, 0xb6, 0xcf, 0xfc, 0xf8, 0xb3, 0x2c, 0x43, 0xe7, 0x22, 0x52, 0x56, 0xc4,
            0xf8, 0x37, 0xa8, 0x65, 0x48, 0xc9, 0x2c, 0xcc, 0x35, 0x48, 0x08, 0x05, 0x98, 0x7c,
            0xb7, 0x0b, 0xe1, 0x7b,
        ]
    );

    let dk2 = pbkdf2_hmac_sha256(b"password", b"salt", 2);
    assert_eq!(
        dk2,
        [
            0xae, 0x4d, 0x0c, 0x95, 0xaf, 0x6b, 0x46, 0xd3, 0x2d, 0x0a, 0xdf, 0xf9, 0x28, 0xf0,
            0x6d, 0xd0, 0x2a, 0x30, 0x3f, 0x8e, 0xf3, 0xc2, 0x51, 0xdf, 0xd6, 0xe2, 0xd8, 0x5a,
            0x95, 0x47, 0x4c, 0x43,
        ]
    );

    let dk4096 = pbkdf2_hmac_sha256(b"password", b"salt", 4096);
    assert_eq!(
        dk4096,
        [
            0xc5, 0xe4, 0x78, 0xd5, 0x92, 0x88, 0xc8, 0x41, 0xaa, 0x53, 0x0d, 0xb6, 0x84, 0x5c,
            0x4c, 0x8d, 0x96, 0x28, 0x93, 0xa0, 0x01, 0xce, 0x4e, 0x11, 0xa4, 0x96, 0x38, 0x73,
            0xaa, 0x98, 0x13, 0x4a,
        ]
    );
}

#[test]
fn test_mask_email_edge_cases() {
    assert_eq!(mask_email("  not-an-email  "), "not-an-email");
    assert_eq!(mask_email(""), "");
    assert_eq!(mask_email("@example.com"), "***@example.com");
    assert_eq!(mask_email("a@example.com"), "a***@example.com");
    assert_eq!(mask_email("ab@example.com"), "a***@example.com");
    assert_eq!(mask_email("abc@example.com"), "a***c@example.com");
    assert_eq!(mask_email("abcde@example.com"), "a***e@example.com");
    assert_eq!(mask_email("abcdef@example.com"), "abc***ef@example.com");
    assert_eq!(
        mask_email("  alice.smith@example.com  "),
        "ali***th@example.com"
    );
    assert_eq!(
        mask_email("  张三李四王五@example.com  "),
        "张三李***王五@example.com"
    );
    assert_eq!(mask_email("a@b@c.com"), "a***@b@c.com");
}

#[test]
fn test_generate_random_password_length_alphabet_and_uniqueness() {
    let p1 = generate_random_password();
    let p2 = generate_random_password();
    assert_eq!(p1.len(), 24);
    assert_eq!(p2.len(), 24);
    assert_ne!(p1, p2);
    for ch in p1.chars().chain(p2.chars()) {
        assert!(ch.is_ascii_alphanumeric());
        assert!(!matches!(ch, '0' | 'O' | 'I' | 'l' | '1'));
    }
}

#[test]
fn test_verify_password_rejects_malformed_pbkdf2_hashes() {
    assert!(!is_password_hashed(""));
    assert!(!is_password_hashed("plain-password"));
    assert!(is_password_hashed(&format!("{PASSWORD_HASH_PREFIX}10$a$b")));

    let malformed_cases = [
        "pbkdf2_sha256$",
        "pbkdf2_sha256$10$AAAA",
        "pbkdf2_sha256$10$AAAA$BBBB$extra",
        "pbkdf2_sha256$notanumber$AAAA$BBBB",
        "pbkdf2_sha256$0$AAAA$BBBB",
        "pbkdf2_sha256$10$***invalid***$AAAA",
        "pbkdf2_sha256$10$AAAA$***invalid***",
        // Valid base64 derived key but only 3 bytes instead of 32 bytes.
        "pbkdf2_sha256$10$AAAA$AAAA",
    ];
    for stored in malformed_cases {
        assert!(
            !verify_password("candidate", stored),
            "malformed hash should fail verification: {stored}"
        );
    }
}

#[test]
fn test_auth_config_new_initial_from_password_branches() {
    let (cfg_env, generated_env) = AuthConfig::new_initial_from_password(Some("EnvPass#1".into()));
    assert!(cfg_env.enabled);
    assert_eq!(cfg_env.username, "admin");
    assert!(is_password_hashed(&cfg_env.password));
    assert!(verify_password("EnvPass#1", &cfg_env.password));
    assert!(generated_env.is_none());
    assert!(!cfg_env.api_token.is_empty());

    let (cfg_blank, generated_blank) = AuthConfig::new_initial_from_password(Some("   \t ".into()));
    let blank_pwd = generated_blank.expect("blank env password should trigger random generation");
    assert_eq!(blank_pwd.len(), 24);
    assert!(verify_password(&blank_pwd, &cfg_blank.password));

    let (cfg_none, generated_none) = AuthConfig::new_initial_from_password(None);
    let none_pwd = generated_none.expect("missing env password should trigger random generation");
    assert_eq!(none_pwd.len(), 24);
    assert!(verify_password(&none_pwd, &cfg_none.password));
}

#[test]
fn test_normalize_brand_icon_variants_and_fallback() {
    for valid in ["split-s", "kinetic-play", "swiss-cobalt", "monochrome-loop"] {
        assert_eq!(normalize_brand_icon(valid), valid);
        assert_eq!(normalize_brand_icon(&format!("  {valid}  ")), valid);
    }
    assert_eq!(normalize_brand_icon(""), DEFAULT_BRAND_ICON);
    assert_eq!(normalize_brand_icon("unknown-icon"), DEFAULT_BRAND_ICON);
    assert_eq!(normalize_brand_icon("SWISS-COBALT"), DEFAULT_BRAND_ICON);
}

#[test]
fn test_resolve_effective_tmdb_api_key_priority_and_trimming() {
    let mut cfg = AppConfig::with_auth(AuthConfig {
        enabled: true,
        username: "admin".to_string(),
        password: String::new(),
        api_token: String::new(),
    });
    assert_eq!(resolve_effective_tmdb_api_key(&cfg), "");

    cfg.telegram.tmdb_api_key = "  tg-key  ".to_string();
    assert_eq!(resolve_effective_tmdb_api_key(&cfg), "tg-key");

    cfg.strm_defaults.tmdb_api_key = "   ".to_string();
    assert_eq!(resolve_effective_tmdb_api_key(&cfg), "tg-key");

    cfg.strm_defaults.tmdb_api_key = "  global-key  ".to_string();
    assert_eq!(resolve_effective_tmdb_api_key(&cfg), "global-key");
}

#[test]
fn test_config_structs_empty_json_deserialization_defaults() {
    use crate::models::sync::{CloudLinkType, StrmMode};

    let auth: AuthConfig = serde_json::from_str("{}").expect("AuthConfig should deserialize");
    assert!(auth.enabled);
    assert_eq!(auth.username, "admin");
    assert!(auth.password.is_empty());
    assert!(auth.api_token.is_empty());

    let google: GoogleGlobalConfig =
        serde_json::from_str("{}").expect("GoogleGlobalConfig should deserialize");
    assert_eq!(google, GoogleGlobalConfig::default());
    assert_eq!(google.qps_limit, 4.0);
    assert_eq!(google.list_delay_ms, 250);
    assert_eq!(google.personal_drive_alias, "我的云端硬盘");

    let oauth: OAuthAppDraft =
        serde_json::from_str("{}").expect("OAuthAppDraft should deserialize");
    assert_eq!(oauth.account_remark, "");
    assert_eq!(
        oauth.redirect_uri,
        "http://127.0.0.1:8686/api/oauth/callback"
    );
    assert_eq!(oauth.scope_mode, "readonly");
    assert!(oauth.custom_scopes.is_empty());
    assert_eq!(OAuthAppDraft::default().account_remark, "Google 主账号");

    let server: ServerConfig = serde_json::from_str("{}").expect("ServerConfig should deserialize");
    assert_eq!(server.gd_webhook_path, "/gd-webhook");
    assert!(server.gd_webhook_secret.is_empty());
    assert_eq!(server.debounce_seconds, 5);
    assert_eq!(server.rclone_wait_seconds, 5);
    assert_eq!(server.fallback_poll_minutes, 15);
    assert!(server.metrics_enabled);
    assert!(server.metrics_loopback_only);
    assert_eq!(server.brand_icon, DEFAULT_BRAND_ICON);
    assert_eq!(ServerConfig::default().gd_webhook_secret.len(), 32);

    let strm_defaults: StrmDefaultsConfig =
        serde_json::from_str("{}").expect("StrmDefaultsConfig should deserialize");
    assert_eq!(strm_defaults, StrmDefaultsConfig::default());
    assert_eq!(strm_defaults.default_strm_mode, StrmMode::Cloud);
    assert_eq!(strm_defaults.default_cloud_link_type, CloudLinkType::Cd2);
    assert_eq!(strm_defaults.default_min_video_size_mb, 10);
    assert_eq!(
        strm_defaults.cross_task_move_conflict_policy,
        "skip_existing"
    );
    assert_eq!(strm_defaults.cross_drive_stash_ttl_minutes, 15);

    let root: FileManagerRoot =
        serde_json::from_str("{}").expect("FileManagerRoot should deserialize");
    assert!(root.id.is_empty() && root.name.is_empty() && root.path.is_empty());

    let rule: CloudStatusRule =
        serde_json::from_str(r#"{"id":"r1","name":"Mount"}"#).expect("CloudStatusRule");
    assert!(rule.enabled);
    assert!(rule.sign_file.is_empty());
    assert!(rule.sign_file_url.is_empty());

    let update: UpdateConfig = serde_json::from_str("{}").expect("UpdateConfig should deserialize");
    assert_eq!(update, UpdateConfig::default());
    assert_eq!(update.channel, "auto");
    assert_eq!(update.check_interval_hours, 6);
    assert!(update.auto_check_enabled);
    assert!(!update.auto_update_enabled);
    assert!(update.notify_on_new_version);

    let logging: LoggingConfig =
        serde_json::from_str("{}").expect("LoggingConfig should deserialize");
    assert_eq!(logging, LoggingConfig::default());
    assert_eq!(logging.log_level, "info");
    assert_eq!(logging.log_dir, "./logs");
    assert_eq!(logging.log_max_size_mb, 10);
    assert_eq!(logging.retention_days, 7);
    assert_eq!(logging.cleanup_cron, "0 3 * * *");

    let health: HealthMonitorConfig =
        serde_json::from_str("{}").expect("HealthMonitorConfig should deserialize");
    assert_eq!(health, HealthMonitorConfig::default());
    assert_eq!(health.mount_probe_interval_secs, 300);
    assert_eq!(health.alert_cooldown_secs, 900);
    assert_eq!(health.pool_healthy_ratio_threshold, 0.5);
    assert_eq!(health.watch_expiry_warn_hours, 12);

    let app: AppConfig = serde_json::from_str("{}").expect("AppConfig should deserialize");
    assert!(app.auth.enabled);
    assert_eq!(app.server.gd_webhook_path, "/gd-webhook");
    assert_eq!(app.logging, LoggingConfig::default());
    assert_eq!(app.update, UpdateConfig::default());
    assert_eq!(app.health_monitor, HealthMonitorConfig::default());
    let serialized = serde_json::to_string(&app).expect("AppConfig should serialize");
    let round_tripped: AppConfig =
        serde_json::from_str(&serialized).expect("AppConfig should round-trip");
    assert_eq!(app, round_tripped);
}

#[test]
fn test_verify_password_rejects_excessive_iterations_and_invalid_salt_bounds() {
    use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};

    let valid_dk = STANDARD_NO_PAD.encode([7u8; 32]);
    let oversized_salt = STANDARD_NO_PAD.encode([1u8; 257]);
    let valid_salt = STANDARD_NO_PAD.encode([2u8; 16]);

    // Iterations above MAX_PBKDF2_ITERATIONS must be rejected immediately without CPU DoS.
    let huge_iters = format!("{PASSWORD_HASH_PREFIX}1000001${valid_salt}${valid_dk}");
    assert!(!verify_password("candidate", &huge_iters));

    let max_u32_iters = format!("{PASSWORD_HASH_PREFIX}{}${valid_salt}${valid_dk}", u32::MAX);
    assert!(!verify_password("candidate", &max_u32_iters));

    // Empty salt and oversized salt (>256 bytes) must be rejected.
    let empty_salt = format!("{PASSWORD_HASH_PREFIX}10$${valid_dk}");
    assert!(!verify_password("candidate", &empty_salt));

    let huge_salt = format!("{PASSWORD_HASH_PREFIX}10${oversized_salt}${valid_dk}");
    assert!(!verify_password("candidate", &huge_salt));
}

#[test]
fn test_config_debug_redacts_secrets_and_preserves_empty_fields() {
    let mut cfg = AppConfig::with_auth(AuthConfig {
        enabled: true,
        username: "admin".to_string(),
        password: "super-secret-password-hash".to_string(),
        api_token: "super-secret-api-token".to_string(),
    });
    cfg.google.proxy_url = "http://proxyuser:proxysecret@proxy.internal:8080".to_string();
    cfg.oauth_draft.client_secret = "oauth-client-secret-xyz".to_string();
    cfg.server.gd_webhook_secret = "gd-webhook-secret-abc".to_string();
    cfg.server.metrics_token = "metrics-bearer-token-def".to_string();
    cfg.strm_defaults.tmdb_api_key = "tmdb-global-key-789".to_string();
    cfg.update.watchtower_token = "watchtower-token-999".to_string();

    let dbg = format!("{cfg:?}");
    for secret in [
        "super-secret-password-hash",
        "super-secret-api-token",
        "proxyuser",
        "proxysecret",
        "oauth-client-secret-xyz",
        "gd-webhook-secret-abc",
        "metrics-bearer-token-def",
        "tmdb-global-key-789",
        "watchtower-token-999",
    ] {
        assert!(
            !dbg.contains(secret),
            "Debug output must not leak secret {secret}"
        );
    }
    assert!(dbg.contains("[REDACTED]"));
    assert!(dbg.contains("http://[REDACTED]@proxy.internal:8080"));

    // Non-credential proxy URL stays readable; malformed/socks5 credential URLs are redacted.
    let plain_proxy = GoogleGlobalConfig {
        proxy_url: "http://proxy.internal:8080".to_string(),
        ..GoogleGlobalConfig::default()
    };
    let plain_proxy_dbg = format!("{plain_proxy:?}");
    assert!(plain_proxy_dbg.contains("http://proxy.internal:8080"));
    assert!(!plain_proxy_dbg.contains("[REDACTED]"));

    let socks_proxy = GoogleGlobalConfig {
        proxy_url: "socks5://alice:topsecret@socks.internal:1080".to_string(),
        ..GoogleGlobalConfig::default()
    };
    let socks_proxy_dbg = format!("{socks_proxy:?}");
    assert!(!socks_proxy_dbg.contains("alice"));
    assert!(!socks_proxy_dbg.contains("topsecret"));
    assert!(socks_proxy_dbg.contains("socks5://[REDACTED]@socks.internal:1080"));

    let malformed_proxy = GoogleGlobalConfig {
        proxy_url: "user:rawpass@proxy.internal:8080".to_string(),
        ..GoogleGlobalConfig::default()
    };
    let malformed_proxy_dbg = format!("{malformed_proxy:?}");
    assert!(!malformed_proxy_dbg.contains("rawpass"));
    assert!(malformed_proxy_dbg.contains("[REDACTED]"));

    let empty_auth = AuthConfig {
        enabled: true,
        username: "admin".to_string(),
        password: "   ".to_string(),
        api_token: String::new(),
    };
    let empty_dbg = format!("{empty_auth:?}");
    assert!(!empty_dbg.contains("[REDACTED]"));

    let empty_google = GoogleGlobalConfig {
        proxy_url: "   ".to_string(),
        ..GoogleGlobalConfig::default()
    };
    let empty_google_dbg = format!("{empty_google:?}");
    assert!(!empty_google_dbg.contains("[REDACTED]"));
}
