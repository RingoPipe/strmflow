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
