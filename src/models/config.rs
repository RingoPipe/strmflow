use super::integrations::{
    AlistTarget, CustomMessageNotifyConfig, EmbyServerConfig, EmbyWebhookPluginConfig,
    MoviePilotConfig, OutboundWebhookConfig, RcloneTarget, RegexMappingRule, TelegramChannelConfig,
    WeChatChannelConfig,
};
use super::sync::{CloudLinkType, StrmMode};
use super::{
    default_max_meta_size_mb, default_meta_exts, default_strm_exts, default_true,
    default_upload_whitelist,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub auth: AuthConfig,
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub google: GoogleGlobalConfig,
    #[serde(default)]
    pub oauth_draft: OAuthAppDraft,
    #[serde(default)]
    pub logging: LoggingConfig,
    #[serde(default)]
    pub mount_checks: Vec<CloudStatusRule>,
    #[serde(default)]
    pub telegram: TelegramChannelConfig,
    #[serde(default)]
    pub wechat: WeChatChannelConfig,
    #[serde(default)]
    pub custom_notify: CustomMessageNotifyConfig,
    #[serde(default)]
    pub rclone_shared_mappings: Vec<RegexMappingRule>,
    #[serde(default)]
    pub rclone_targets: Vec<RcloneTarget>,
    #[serde(default)]
    pub alist_targets: Vec<AlistTarget>,
    #[serde(default)]
    pub emby_servers: Vec<EmbyServerConfig>,
    #[serde(default)]
    pub emby_webhook: EmbyWebhookPluginConfig,
    #[serde(default)]
    pub moviepilot: MoviePilotConfig,
    #[serde(default)]
    pub outbound_webhooks: Vec<OutboundWebhookConfig>,
    #[serde(default)]
    pub strm_defaults: StrmDefaultsConfig,
    #[serde(default)]
    pub file_manager_roots: Vec<FileManagerRoot>,
    #[serde(default)]
    pub update: UpdateConfig,
}

impl AppConfig {
    /// Builds an `AppConfig` with the provided `AuthConfig` and default values for
    /// all other fields, avoiding a redundant `AuthConfig::default()` password hash.
    pub fn with_auth(auth: AuthConfig) -> Self {
        Self {
            auth,
            server: ServerConfig::default(),
            google: GoogleGlobalConfig::default(),
            oauth_draft: OAuthAppDraft::default(),
            logging: LoggingConfig::default(),
            mount_checks: Vec::new(),
            telegram: TelegramChannelConfig::default(),
            wechat: WeChatChannelConfig::default(),
            custom_notify: CustomMessageNotifyConfig::default(),
            rclone_shared_mappings: Vec::new(),
            rclone_targets: Vec::new(),
            alist_targets: Vec::new(),
            emby_servers: Vec::new(),
            emby_webhook: EmbyWebhookPluginConfig::default(),
            moviepilot: MoviePilotConfig::default(),
            outbound_webhooks: Vec::new(),
            strm_defaults: StrmDefaultsConfig::default(),
            file_manager_roots: Vec::new(),
            update: UpdateConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateConfig {
    /// "auto" (follow active deployment channel) | "stable" | "dev"
    #[serde(default = "default_update_channel")]
    pub channel: String,
    #[serde(default = "super::default_true")]
    pub auto_check_enabled: bool,
    #[serde(default = "default_update_check_interval_hours")]
    pub check_interval_hours: u64,
    #[serde(default)]
    pub auto_update_enabled: bool,
    #[serde(default = "super::default_true")]
    pub notify_on_new_version: bool,
    #[serde(default)]
    pub watchtower_url: String,
    #[serde(default)]
    pub watchtower_token: String,
    #[serde(default)]
    pub clear_watchtower_token: bool,
}

fn default_update_channel() -> String {
    "auto".to_string()
}

fn default_update_check_interval_hours() -> u64 {
    6
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            channel: default_update_channel(),
            auto_check_enabled: true,
            check_interval_hours: default_update_check_interval_hours(),
            auto_update_enabled: false,
            notify_on_new_version: true,
            watchtower_url: String::new(),
            watchtower_token: String::new(),
            clear_watchtower_token: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileManagerRoot {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrmDefaultsConfig {
    #[serde(default = "default_strm_root_dir")]
    pub default_strm_output_root: String,
    #[serde(default = "default_strm_mode_cloud")]
    pub default_strm_mode: StrmMode,
    #[serde(default = "default_link_cd2")]
    pub default_cloud_link_type: CloudLinkType,
    #[serde(default = "default_cd2_base_url")]
    pub default_cloud_base_url: String,
    #[serde(default)]
    pub default_cloud_url_suffix: String,
    #[serde(default = "super::default_strm_exts")]
    pub default_strm_exts: String,
    #[serde(default = "super::default_meta_exts")]
    pub default_meta_exts: String,
    #[serde(default = "super::default_upload_whitelist")]
    pub default_upload_whitelist: String,
    #[serde(default = "default_exclude_kws")]
    pub default_exclude_keywords: String,
    #[serde(default = "default_min_size_10")]
    pub default_min_video_size_mb: u64,
    #[serde(default = "super::default_max_meta_size_mb")]
    pub default_max_meta_size_mb: u64,
    #[serde(default = "super::default_true")]
    pub default_oversized_meta_approval_enabled: bool,
    #[serde(default = "super::default_true")]
    pub default_circuit_breaker_enabled: bool,
}

fn default_strm_root_dir() -> String {
    "./strm_output".to_string()
}
fn default_strm_mode_cloud() -> StrmMode {
    StrmMode::Cloud
}
fn default_link_cd2() -> CloudLinkType {
    CloudLinkType::Cd2
}
fn default_cd2_base_url() -> String {
    "http://127.0.0.1:19798".to_string()
}
fn default_exclude_kws() -> String {
    "sample;预告;@eaDir".to_string()
}
fn default_min_size_10() -> u64 {
    10
}

impl Default for StrmDefaultsConfig {
    fn default() -> Self {
        Self {
            default_strm_output_root: default_strm_root_dir(),
            default_strm_mode: StrmMode::Cloud,
            default_cloud_link_type: CloudLinkType::Cd2,
            default_cloud_base_url: default_cd2_base_url(),
            default_cloud_url_suffix: String::new(),
            default_strm_exts: default_strm_exts(),
            default_meta_exts: default_meta_exts(),
            default_upload_whitelist: default_upload_whitelist(),
            default_exclude_keywords: default_exclude_kws(),
            default_min_video_size_mb: 10,
            default_max_meta_size_mb: default_max_meta_size_mb(),
            default_oversized_meta_approval_enabled: default_true(),
            default_circuit_breaker_enabled: default_true(),
        }
    }
}

pub const PASSWORD_HASH_PREFIX: &str = "pbkdf2_sha256$";
#[cfg(not(test))]
const PBKDF2_ITERATIONS: u32 = 100_000;
#[cfg(test)]
const PBKDF2_ITERATIONS: u32 = 1_000;
const INITIAL_PASSWORD_LEN: usize = 24;
const INITIAL_PASSWORD_ALPHABET: &[u8] =
    b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

pub fn mask_email(email: &str) -> String {
    let trimmed = email.trim();
    let Some((local, domain)) = trimmed.split_once('@') else {
        return trimmed.to_string();
    };
    let chars: Vec<char> = local.chars().collect();
    if chars.is_empty() {
        return format!("***@{}", domain);
    }
    let masked_local = if chars.len() <= 2 {
        format!("{}***", chars[0])
    } else if chars.len() <= 5 {
        format!("{}***{}", chars[0], chars[chars.len() - 1])
    } else {
        let head: String = chars[..3].iter().collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        format!("{}***{}", head, tail)
    };
    format!("{}@{}", masked_local, domain)
}

pub fn generate_random_password() -> String {
    use rand::{rngs::OsRng, RngCore};

    let mut out = String::with_capacity(INITIAL_PASSWORD_LEN);
    let mut buf = [0u8; 32];
    let limit =
        (u8::MAX as usize / INITIAL_PASSWORD_ALPHABET.len()) * INITIAL_PASSWORD_ALPHABET.len();
    while out.len() < INITIAL_PASSWORD_LEN {
        OsRng.fill_bytes(&mut buf);
        for &b in &buf {
            if (b as usize) < limit {
                out.push(
                    INITIAL_PASSWORD_ALPHABET[(b as usize) % INITIAL_PASSWORD_ALPHABET.len()]
                        as char,
                );
                if out.len() == INITIAL_PASSWORD_LEN {
                    break;
                }
            }
        }
    }
    out
}

fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;

    type HmacSha256 = Hmac<Sha256>;
    let base_mac = HmacSha256::new_from_slice(password).expect("HMAC accepts any key length");
    let mut mac = base_mac.clone();
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = mac.finalize().into_bytes().into();
    let mut out = u;

    for _ in 1..iterations {
        let mut mac = base_mac.clone();
        mac.update(&u);
        u = mac.finalize().into_bytes().into();
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    out
}

pub fn is_password_hashed(stored: &str) -> bool {
    stored.starts_with(PASSWORD_HASH_PREFIX)
}

pub fn hash_password(plaintext: &str) -> String {
    use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};
    use rand::{rngs::OsRng, RngCore};

    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let dk = pbkdf2_hmac_sha256(plaintext.as_bytes(), &salt, PBKDF2_ITERATIONS);
    format!(
        "{}{}${}${}",
        PASSWORD_HASH_PREFIX,
        PBKDF2_ITERATIONS,
        STANDARD_NO_PAD.encode(salt),
        STANDARD_NO_PAD.encode(dk)
    )
}

pub fn verify_password(candidate: &str, stored: &str) -> bool {
    use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine};

    if candidate.is_empty() || stored.is_empty() {
        return false;
    }
    if let Some(rest) = stored.strip_prefix(PASSWORD_HASH_PREFIX) {
        let mut parts = rest.split('$');
        let (Some(iter_str), Some(salt_b64), Some(dk_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        let Ok(iterations) = iter_str.parse::<u32>() else {
            return false;
        };
        if iterations == 0 {
            return false;
        }
        let Ok(salt) = STANDARD_NO_PAD.decode(salt_b64) else {
            return false;
        };
        let Ok(expected_dk) = STANDARD_NO_PAD.decode(dk_b64) else {
            return false;
        };
        if expected_dk.len() != 32 {
            return false;
        }
        let derived = pbkdf2_hmac_sha256(candidate.as_bytes(), &salt, iterations);
        constant_time_eq(&derived, &expected_dk)
    } else {
        // Legacy plaintext password compatibility for existing installations.
        constant_time_eq(candidate.as_bytes(), stored.as_bytes())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(default = "super::default_true")]
    pub enabled: bool,
    #[serde(default = "default_auth_username")]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub api_token: String,
}

fn default_auth_username() -> String {
    "admin".to_string()
}

impl AuthConfig {
    /// Initializes first-run authentication config.
    /// Uses `STRMFLOW_ADMIN_PASSWORD` when set and non-empty; otherwise generates a
    /// cryptographically random initial password and returns it for one-time startup logging.
    pub fn new_initial_from_env() -> (Self, Option<String>) {
        let env_password = std::env::var("STRMFLOW_ADMIN_PASSWORD")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let (raw_password, generated_password) = match env_password {
            Some(pwd) => (pwd, None),
            None => {
                let pwd = generate_random_password();
                (pwd.clone(), Some(pwd))
            }
        };
        (
            Self {
                enabled: true,
                username: "admin".to_string(),
                password: hash_password(&raw_password),
                api_token: Uuid::new_v4().to_string(),
            },
            generated_password,
        )
    }
}

impl Default for AuthConfig {
    fn default() -> Self {
        let initial_password = generate_random_password();
        Self {
            enabled: true,
            username: "admin".to_string(),
            password: hash_password(&initial_password),
            api_token: Uuid::new_v4().to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default)]
    pub public_url: String,
    #[serde(default)]
    pub oauth_redirect_uri: String,
    #[serde(default = "default_gd_webhook_path")]
    pub gd_webhook_path: String,
    #[serde(default)]
    pub gd_webhook_secret: String,
    #[serde(default)]
    pub restrict_to_domain: bool,
    #[serde(default)]
    pub ssl_enabled: bool,
    #[serde(default)]
    pub ssl_cert_path: String,
    #[serde(default)]
    pub ssl_key_path: String,
    #[serde(default = "default_debounce")]
    pub debounce_seconds: u64,
    #[serde(default = "default_rclone_wait")]
    pub rclone_wait_seconds: u64,
    #[serde(default = "default_fallback_poll")]
    pub fallback_poll_minutes: u64,
    #[serde(default = "default_metrics_enabled")]
    pub metrics_enabled: bool,
    #[serde(default)]
    pub metrics_token: String,
    #[serde(default = "default_metrics_loopback_only")]
    pub metrics_loopback_only: bool,
    #[serde(default)]
    pub block_private_outbound: bool,
    #[serde(default)]
    pub outbound_allowlist: Vec<String>,
    #[serde(default = "default_brand_icon")]
    pub brand_icon: String,
}

pub const DEFAULT_BRAND_ICON: &str = "swiss-cobalt";

pub fn normalize_brand_icon(raw: &str) -> String {
    match raw.trim() {
        "split-s" | "kinetic-play" | "swiss-cobalt" | "monochrome-loop" => raw.trim().to_string(),
        _ => DEFAULT_BRAND_ICON.to_string(),
    }
}

fn default_brand_icon() -> String {
    DEFAULT_BRAND_ICON.to_string()
}

fn default_gd_webhook_path() -> String {
    "/gd-webhook".to_string()
}
fn default_debounce() -> u64 {
    5
}
fn default_rclone_wait() -> u64 {
    5
}
fn default_fallback_poll() -> u64 {
    15
}
fn default_metrics_enabled() -> bool {
    true
}
fn default_metrics_loopback_only() -> bool {
    true
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            public_url: String::new(),
            oauth_redirect_uri: String::new(),
            gd_webhook_path: "/gd-webhook".to_string(),
            gd_webhook_secret: Uuid::new_v4().simple().to_string(),
            restrict_to_domain: false,
            ssl_enabled: false,
            ssl_cert_path: String::new(),
            ssl_key_path: String::new(),
            debounce_seconds: 5,
            rclone_wait_seconds: 5,
            fallback_poll_minutes: 15,
            metrics_enabled: true,
            metrics_token: String::new(),
            metrics_loopback_only: true,
            block_private_outbound: false,
            outbound_allowlist: Vec::new(),
            brand_icon: default_brand_icon(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleGlobalConfig {
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default = "default_qps")]
    pub qps_limit: f64,
    #[serde(default = "default_list_delay_ms")]
    pub list_delay_ms: u64,
    #[serde(default = "default_personal_name")]
    pub personal_drive_alias: String,
}

fn default_qps() -> f64 {
    4.0
}
fn default_list_delay_ms() -> u64 {
    250
}
fn default_personal_name() -> String {
    "我的云端硬盘".to_string()
}

impl Default for GoogleGlobalConfig {
    fn default() -> Self {
        Self {
            proxy_url: String::new(),
            qps_limit: 4.0,
            list_delay_ms: 250,
            personal_drive_alias: "我的云端硬盘".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthAppDraft {
    #[serde(default)]
    pub account_remark: String,
    #[serde(default)]
    pub reuse_account_id: String,
    #[serde(default)]
    pub target_account_id: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default = "default_redirect_uri")]
    pub redirect_uri: String,
    #[serde(default = "default_scope_mode")]
    pub scope_mode: String, // "readonly" | "readwrite" | "gcp_sa_builder" | "org_group_admin" | "full_admin_all"
    #[serde(default)]
    pub custom_scopes: Vec<String>,
    #[serde(default)]
    pub login_hint: String,
}

fn default_redirect_uri() -> String {
    "http://127.0.0.1:8686/api/oauth/callback".to_string()
}
fn default_scope_mode() -> String {
    "readonly".to_string()
}

impl Default for OAuthAppDraft {
    fn default() -> Self {
        Self {
            account_remark: "Google 主账号".to_string(),
            reuse_account_id: String::new(),
            target_account_id: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            redirect_uri: default_redirect_uri(),
            scope_mode: "readonly".to_string(),
            custom_scopes: Vec::new(),
            login_hint: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggingConfig {
    #[serde(default = "default_log_level")]
    pub log_level: String, // "quiet" | "info" | "debug"
    #[serde(default = "super::default_true")]
    pub log_save_enabled: bool,
    #[serde(default = "default_log_dir")]
    pub log_dir: String,
    #[serde(default = "default_log_max_size_mb")]
    pub log_max_size_mb: u64,
    #[serde(default = "super::default_true")]
    pub cleanup_enabled: bool,
    #[serde(default = "default_log_retention_days")]
    pub retention_days: u64,
    #[serde(default = "default_log_cleanup_cron")]
    pub cleanup_cron: String,
}

fn default_log_level() -> String {
    "info".to_string()
}
fn default_log_dir() -> String {
    "./logs".to_string()
}
fn default_log_max_size_mb() -> u64 {
    10
}
fn default_log_retention_days() -> u64 {
    7
}
fn default_log_cleanup_cron() -> String {
    "0 3 * * *".to_string()
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            log_level: default_log_level(),
            log_save_enabled: true,
            log_dir: default_log_dir(),
            log_max_size_mb: default_log_max_size_mb(),
            cleanup_enabled: true,
            retention_days: default_log_retention_days(),
            cleanup_cron: default_log_cleanup_cron(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudStatusRule {
    pub id: String,
    pub name: String,
    #[serde(default = "super::default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub sign_file: String,
    #[serde(default)]
    pub sign_file_url: String,
}

#[cfg(test)]
mod tests {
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
}
