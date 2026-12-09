use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    pub outbound_webhooks: Vec<OutboundWebhookConfig>,
    #[serde(default)]
    pub strm_defaults: StrmDefaultsConfig,
    #[serde(default)]
    pub file_manager_roots: Vec<FileManagerRoot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileManagerRoot {
    pub id: String,
    pub name: String,
    pub path: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            auth: AuthConfig::default(),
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
            outbound_webhooks: Vec::new(),
            strm_defaults: StrmDefaultsConfig::default(),
            file_manager_roots: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    #[serde(default = "default_strm_exts")]
    pub default_strm_exts: String,
    #[serde(default = "default_meta_exts")]
    pub default_meta_exts: String,
    #[serde(default = "default_upload_whitelist")]
    pub default_upload_whitelist: String,
    #[serde(default = "default_exclude_kws")]
    pub default_exclude_keywords: String,
    #[serde(default = "default_min_size_10")]
    pub default_min_video_size_mb: u64,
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
        }
    }
}

pub const PASSWORD_HASH_PREFIX: &str = "pbkdf2_sha256$";
const PBKDF2_ITERATIONS: u32 = 100_000;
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
    let limit = (u8::MAX as usize / INITIAL_PASSWORD_ALPHABET.len()) * INITIAL_PASSWORD_ALPHABET.len();
    while out.len() < INITIAL_PASSWORD_LEN {
        OsRng.fill_bytes(&mut buf);
        for &b in &buf {
            if (b as usize) < limit {
                out.push(INITIAL_PASSWORD_ALPHABET[(b as usize) % INITIAL_PASSWORD_ALPHABET.len()] as char);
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
    let mut mac = HmacSha256::new_from_slice(password).expect("HMAC accepts any key length");
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = mac.finalize().into_bytes().into();
    let mut out = u;

    for _ in 1..iterations {
        let mut mac = HmacSha256::new_from_slice(password).expect("HMAC accepts any key length");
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    pub enabled: bool,
    pub username: String,
    pub password: String,
    pub api_token: String,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub public_url: String,
    pub gd_webhook_path: String,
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
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    pub log_level: String, // "quiet" | "info" | "debug"
    pub log_save_enabled: bool,
    pub log_dir: String,
    pub log_max_size_mb: u64,
    pub cleanup_enabled: bool,
    pub retention_days: u64,
    pub cleanup_cron: String,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            log_level: "info".to_string(),
            log_save_enabled: true,
            log_dir: "./logs".to_string(),
            log_max_size_mb: 10,
            cleanup_enabled: true,
            retention_days: 7,
            cleanup_cron: "0 3 * * *".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudStatusRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(default)]
    pub sign_file: String,
    #[serde(default)]
    pub sign_file_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelegramChannelConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default)]
    pub chat_id: String,
    #[serde(default)]
    pub user_whitelist: String,
    #[serde(default = "default_true")]
    pub use_google_proxy: bool,
    #[serde(default = "default_true")]
    pub notify_realtime_strm: bool,
    #[serde(default = "default_true")]
    pub notify_sync_task: bool,
    #[serde(default = "default_true")]
    pub notify_circuit_breaker: bool,
    #[serde(default = "default_true")]
    pub notify_emby_event: bool,
    #[serde(default)]
    pub filter_words: String,
}

impl Default for TelegramChannelConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_token: String::new(),
            chat_id: String::new(),
            user_whitelist: String::new(),
            use_google_proxy: true,
            notify_realtime_strm: true,
            notify_sync_task: true,
            notify_circuit_breaker: true,
            notify_emby_event: true,
            filter_words: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeChatChannelConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_wechat_mode")]
    pub mode: String, // "app" | "webhook_bot"
    #[serde(default)]
    pub corpid: String,
    #[serde(default)]
    pub appsecret: String,
    #[serde(default)]
    pub agentid: String,
    #[serde(default = "default_touser")]
    pub touser: String,
    #[serde(default = "default_wechat_proxy")]
    pub proxy_url: String,
    #[serde(default)]
    pub bot_webhook_key: String,
    #[serde(default = "default_true")]
    pub notify_realtime_strm: bool,
    #[serde(default = "default_true")]
    pub notify_sync_task: bool,
    #[serde(default = "default_true")]
    pub notify_circuit_breaker: bool,
    #[serde(default = "default_true")]
    pub notify_emby_event: bool,
    #[serde(default)]
    pub filter_words: String,
}

fn default_wechat_mode() -> String {
    "app".to_string()
}
fn default_touser() -> String {
    "@all".to_string()
}
fn default_wechat_proxy() -> String {
    "https://qyapi.weixin.qq.com".to_string()
}

impl Default for WeChatChannelConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "app".to_string(),
            corpid: String::new(),
            appsecret: String::new(),
            agentid: String::new(),
            touser: "@all".to_string(),
            proxy_url: default_wechat_proxy(),
            bot_webhook_key: String::new(),
            notify_realtime_strm: true,
            notify_sync_task: true,
            notify_circuit_breaker: true,
            notify_emby_event: true,
            filter_words: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomMessageNotifyConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_custom_notify_name")]
    pub name: String,
    #[serde(default = "default_post_method")]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default = "default_msg_template")]
    pub body_template: String,
}

fn default_custom_notify_name() -> String {
    "自定义推送 (Bark / 飞书 / Gotify)".to_string()
}
fn default_post_method() -> String {
    "POST".to_string()
}
fn default_msg_template() -> String {
    r#"{"title": "{{title}}", "content": "{{content}}"}"#.to_string()
}

impl Default for CustomMessageNotifyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            name: default_custom_notify_name(),
            method: "POST".to_string(),
            url: String::new(),
            headers: HashMap::new(),
            body_template: default_msg_template(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathRule {
    pub from_prefix: String,
    pub to_prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegexMappingRule {
    pub regex: String,
    pub replacement: String,
}

fn default_rclone_endpoint() -> String {
    "/vfs/refresh".to_string()
}
fn default_timeout_60() -> u64 {
    60
}
fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RcloneTarget {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub host: String,
    #[serde(default = "default_rclone_endpoint")]
    pub endpoint: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_password: bool,
    #[serde(default = "default_timeout_60")]
    pub timeout_seconds: u64,
    #[serde(default = "default_true")]
    pub wait_sync: bool,
    #[serde(default)]
    pub mappings: Vec<PathRule>,
    #[serde(default)]
    pub regex_mappings: Vec<RegexMappingRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlistTarget {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub host: String,
    #[serde(default)]
    pub token: String,
    #[serde(default = "default_timeout_60")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub mappings: Vec<PathRule>,
    #[serde(default)]
    pub regex_mappings: Vec<RegexMappingRule>,
}

fn default_delay_1() -> u64 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyServerConfig {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub host: String,
    #[serde(default)]
    pub public_host: String,
    pub api_key: String,
    #[serde(default = "default_delay_1")]
    pub time_delay: u64,
    #[serde(default = "default_true")]
    pub refresh_on_strm: bool,
    #[serde(default = "default_true")]
    pub refresh_on_metadata: bool,
    #[serde(default = "default_true")]
    pub refresh_on_wash: bool,
    #[serde(default)]
    pub path_mappings: Vec<PathRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyWebhookPluginConfig {
    pub callback_secret: String,
    pub push_library_new_to_notify: bool,
    pub sync_delete_enabled: bool,
    pub sync_delete_exclude_dirs: String,
}

impl Default for EmbyWebhookPluginConfig {
    fn default() -> Self {
        Self {
            callback_secret: Uuid::new_v4().simple().to_string(),
            push_library_new_to_notify: true,
            sync_delete_enabled: false,
            sync_delete_exclude_dirs: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookFormat {
    NativeJson,
    Clouddrive2Compat,
    CustomTemplate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundWebhookConfig {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub url: String,
    #[serde(default = "default_timeout_60")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub secret: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_secret: bool,
    pub format: WebhookFormat,
    #[serde(default = "default_true")]
    pub notify_unmatched: bool,
    #[serde(default)]
    pub expand_folder_delete: bool,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub custom_body_template: String,
    #[serde(default)]
    pub path_mappings: Vec<PathRule>,
    #[serde(default)]
    pub regex_mappings: Vec<RegexMappingRule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GoogleAuthType {
    #[default]
    #[serde(rename = "oauth", alias = "o_auth", alias = "oauth2")]
    OAuth,
    ServiceAccount,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleAccount {
    pub id: String,
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub auth_type: GoogleAuthType,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub sa_private_key: String,
    #[serde(default)]
    pub sa_project_id: String,
    #[serde(default)]
    pub sa_token_uri: String,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub read_only_lock: bool,
    #[serde(default)]
    pub oauth_scopes: String,
    pub created_at: DateTime<Utc>,
}

impl GoogleAccount {
    pub fn is_service_account(&self) -> bool {
        self.auth_type == GoogleAuthType::ServiceAccount
    }

    pub fn effective_token_uri(&self) -> &str {
        let u = self.sa_token_uri.trim();
        if u.is_empty() {
            "https://oauth2.googleapis.com/token"
        } else {
            u
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PoolScheduleStrategy {
    #[default]
    LeastInflight,
    RoundRobin,
    Failover,
}

fn default_pool_concurrency() -> usize {
    4
}
fn default_pool_cooldown() -> u64 {
    15
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountPool {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub strategy: PoolScheduleStrategy,
    #[serde(default = "default_pool_concurrency")]
    pub max_concurrency: usize,
    #[serde(default = "default_pool_cooldown")]
    pub cooldown_base_secs: u64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountHealthSnapshot {
    pub account_id: String,
    /// "healthy" | "cooling" | "dead" | "disabled"
    pub status: String,
    pub inflight: usize,
    pub total_requests: u64,
    pub total_errors: u64,
    pub avg_latency_ms: u64,
    pub consecutive_failures: u32,
    pub cooldown_remaining_secs: u64,
    pub dead_reason: Option<String>,
    pub denied_drives: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountDriveRole {
    pub account_id: String,
    pub drive_id: String,
    /// "manager" | "content_manager" | "contributor" | "commenter" | "viewer" | "no_access" | "error"
    pub role: String,
    #[serde(default)]
    pub can_read: bool,
    #[serde(default)]
    pub can_upload: bool,
    #[serde(default)]
    pub can_trash_move: bool,
    #[serde(default)]
    pub error: String,
    pub checked_at: DateTime<Utc>,
}

// ============================================================================
// Auto SA Provisioning & Shared Drive Permission Management DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcpProjectBrief {
    pub project_id: String,
    pub name: String,
    pub lifecycle_state: String,
    #[serde(default)]
    pub existing_sa_count: Option<usize>,
    #[serde(default)]
    pub drive_api_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrivePermissionBrief {
    pub id: String,
    pub perm_type: String, // "user" | "group" | "domain" | "anyone"
    pub role: String,      // "organizer" | "fileOrganizer" | "writer" | "commenter" | "reader"
    pub email_address: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveAdminCheckItem {
    pub drive_id: String,
    pub drive_name: String,
    pub can_manage_members: bool,
    pub domain_users_only: bool,
    pub total_members: usize,
    pub group_members: usize,
    pub direct_sa_members: usize,
    pub remaining_slots: usize,
    pub already_present_count: usize,
    pub error: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaProvisionRunReq {
    /// Whether to generate new SAs via `gcp_account_id`; if false, uses existing `pool_id` / `account_ids`.
    #[serde(default)]
    pub generate_sas: bool,
    #[serde(default)]
    pub gcp_account_id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub create_new_project: bool,
    #[serde(default)]
    pub new_project_name: String,
    #[serde(default)]
    pub sa_count: usize,
    #[serde(default)]
    pub sa_name_prefix: String,
    #[serde(default = "default_true")]
    pub read_only_lock: bool,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub new_pool_name: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    /// "generate_only" | "org_group" | "free_group" | "direct_sa"
    #[serde(default)]
    pub auth_mode: String,
    /// For "org_group": OAuth account of Cloud Identity / Workspace domain admin.
    #[serde(default)]
    pub org_group_account_id: String,
    /// For "org_group" or "free_group": target group email (e.g. sa-pool@example.com or xxx@googlegroups.com).
    #[serde(default)]
    pub group_email: String,
    #[serde(default)]
    pub group_name: String,
    #[serde(default = "default_true")]
    pub create_group_if_missing: bool,
    /// For "org_group", "free_group" (when `grant_group_to_drives=true`), or "direct_sa": Shared Drive Manager OAuth account.
    #[serde(default)]
    pub drive_admin_account_id: String,
    #[serde(default)]
    pub drive_ids: Vec<String>,
    /// "reader" | "fileOrganizer" | "contributor"
    #[serde(default)]
    pub drive_role: String,
    /// For "free_group": whether to also call Drive API to add `group_email` onto `drive_ids`.
    #[serde(default = "default_true")]
    pub grant_group_to_drives: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaProvisionStepLog {
    pub stage: String,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaProvisionRunReport {
    pub project_id: String,
    pub pool_id: String,
    pub auth_mode: String,
    pub created_sa_count: usize,
    pub created_sa_emails: Vec<String>,
    pub target_sa_emails: Vec<String>,
    pub group_email: String,
    pub group_members_added: usize,
    pub group_members_skipped: usize,
    pub drive_perms_created: usize,
    pub drive_perms_updated: usize,
    pub drive_perms_skipped: usize,
    pub cancelled: bool,
    pub duration_ms: u128,
    pub steps: Vec<SaProvisionStepLog>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaProvisionRevokeReq {
    pub drive_admin_account_id: String,
    pub drive_ids: Vec<String>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    /// Optional explicit group email to revoke instead of (or in addition to) pool SA emails.
    #[serde(default)]
    pub group_email: String,
    #[serde(default = "default_true")]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaRevokeItem {
    pub drive_id: String,
    pub drive_name: String,
    pub permission_id: String,
    pub perm_type: String,
    pub email: String,
    pub role: String,
    pub revoked: bool,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaProvisionRevokeReport {
    pub dry_run: bool,
    pub matched: usize,
    pub revoked: usize,
    pub items: Vec<SaRevokeItem>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgGroupBrief {
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub direct_members_count: Option<usize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaCleanupReq {
    #[serde(default = "default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    // Stage 1: Shared Drive Permission Revoke
    #[serde(default)]
    pub revoke_drive_permissions: bool,
    #[serde(default)]
    pub drive_admin_account_id: String,
    #[serde(default)]
    pub drive_ids: Vec<String>,
    #[serde(default)]
    pub group_email: String,
    // Stage 2: Org Group Cleanup (Mode 1)
    #[serde(default)]
    pub remove_from_org_group: bool,
    #[serde(default)]
    pub delete_org_group: bool,
    #[serde(default)]
    pub org_group_account_id: String,
    // Stage 3: Cloud GCP SA Deletion (keeps GCP project intact)
    #[serde(default)]
    pub delete_gcp_sas: bool,
    #[serde(default)]
    pub gcp_account_id: String,
    // Stage 4: Local StrmFlow Record Cleanup
    #[serde(default)]
    pub delete_local_sas: bool,
    #[serde(default)]
    pub delete_pool: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgGroupCleanupMemberItem {
    pub group_email: String,
    pub member_email: String,
    pub removed: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcpSaCleanupItem {
    pub project_id: String,
    pub sa_email: String,
    pub exists_in_gcp: bool,
    pub deleted: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSaCleanupItem {
    pub account_id: String,
    pub name: String,
    pub email: String,
    pub shared_with_other_pools: bool,
    pub used_as_drive_primary: bool,
    pub will_delete: bool,
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaCleanupReport {
    pub dry_run: bool,
    pub cancelled: bool,
    pub duration_ms: u128,
    pub total_matched: usize,
    pub total_executed: usize,
    // Stage 1
    pub drive_matched: usize,
    pub drive_revoked: usize,
    pub drive_items: Vec<SaRevokeItem>,
    // Stage 2
    pub is_free_google_group: bool,
    pub free_group_manage_url: String,
    pub org_group_email: String,
    pub org_group_members_matched: usize,
    pub org_group_members_removed: usize,
    pub org_group_members: Vec<OrgGroupCleanupMemberItem>,
    pub org_group_will_delete: bool,
    pub org_group_deleted: bool,
    // Stage 3
    pub gcp_sas_matched: usize,
    pub gcp_sas_deleted: usize,
    pub gcp_sas: Vec<GcpSaCleanupItem>,
    // Stage 4
    pub local_sas_matched: usize,
    pub local_sas_deleted: usize,
    pub local_sas: Vec<LocalSaCleanupItem>,
    pub pool_will_delete: bool,
    pub pool_deleted: bool,
    pub unbound_drives: Vec<String>,
    // Logs & Errors
    pub steps: Vec<SaProvisionStepLog>,
    pub errors: Vec<String>,
}

fn default_pull_concurrency_mode() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveRecord {
    pub drive_id: String,
    pub account_id: String,
    #[serde(default)]
    pub watch_account_id: String, // Optional dedicated account (e.g. non-expiring SA) for Push Watch & incremental sync; empty = fallback to account_id
    #[serde(default)]
    pub pool_id: String,
    #[serde(default = "default_pull_concurrency_mode")]
    pub pull_concurrency_mode: String, // "auto" | "manual"
    #[serde(default)]
    pub pull_concurrency: usize, // auto: 0 = uncalibrated, >0 = calibrated locked; manual: >=1 user stream count
    #[serde(default)]
    pub pull_stream_cap: usize, // 0 = use empirically recommended cap by carrier size & projects; >0 = user cap override
    #[serde(default)]
    pub pull_calibrated_at: Option<DateTime<Utc>>,
    pub drive_name: String,
    #[serde(default)]
    pub remark: String,
    pub is_team_drive: bool,
    pub start_page_token: String,
    pub watch_channel_id: String,
    pub watch_resource_id: String,
    pub watch_expiration: Option<i64>,
    pub total_nodes: i64,
    pub last_full_sync_at: Option<DateTime<Utc>>,
    pub last_inc_sync_at: Option<DateTime<Utc>>,
}

impl DriveRecord {
    /// Returns the dedicated Watch/incremental account ID if configured, otherwise falls back to `account_id`.
    pub fn effective_watch_account_id(&self) -> &str {
        let w = self.watch_account_id.trim();
        if !w.is_empty() {
            w
        } else {
            self.account_id.as_str()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudNode {
    pub id: String,
    pub drive_id: String,
    pub parent_id: String,
    pub name: String,
    pub mime_type: String,
    pub is_dir: bool,
    pub size: i64,
    pub md5_checksum: String,
    pub modified_time: i64,
    pub shortcut_target_id: String,
    pub shortcut_target_mime: String,
    pub trashed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrmMode {
    Local,
    Cloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudLinkType {
    Cd2,
    Alist,
    FastembyRedia,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaDownloadSource {
    DriveApi,
    LocalMount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaConflictPolicy {
    CloudOverwrite,
    KeepLocal,
    LocalUpload,
    NewerWins,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaLocalOnlyPolicy {
    DeleteLocal,
    KeepLocal,
    KeepUnlessCloudDeleted,
    UploadToCloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncTriggerMode {
    FullTree,
    FullLocal,
    IncrementalApi,
    RealtimeWebhook,
}

fn default_true() -> bool {
    true
}

fn default_strm_exts() -> String {
    ".mkv;.mp4;.avi;.ts;.m2ts;.iso;.mov;.wmv;.flv;.rmvb;.webm;.mpg;.mpeg".to_string()
}

fn default_meta_exts() -> String {
    ".nfo;.jpg;.jpeg;.png;.webp;.tbn;.svg;.ass;.srt;.ssa;.sup".to_string()
}

fn default_upload_whitelist() -> String {
    ".nfo;.jpg;.jpeg;.png;.svg;.ass;.srt;.sup".to_string()
}

fn default_max_delete_count() -> usize {
    200
}

fn default_max_delete_ratio() -> f64 {
    0.15
}

fn default_threads() -> usize {
    0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskFolderMapping {
    pub cloud_path: String,
    #[serde(default)]
    pub cloud_folder_id: String,
    #[serde(default)]
    pub strm_sub_dir: String,
    #[serde(default)]
    pub local_mount_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncTask {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,

    pub drive_id: String,
    pub cloud_monitor_path: String,
    pub cloud_monitor_folder_id: String,
    #[serde(default)]
    pub local_mount_root: String,
    pub strm_output_dir: String,
    #[serde(default)]
    pub folder_mappings: Vec<TaskFolderMapping>,
    #[serde(default)]
    pub mount_check_group_id: String,

    #[serde(default)]
    pub realtime_webhook_enabled: bool,
    #[serde(default)]
    pub poll_interval_seconds: u64,
    #[serde(default)]
    pub full_sync_interval_hours: u64,
    #[serde(default = "default_threads")]
    pub num_threads: usize, // Metadata download streams (0 = auto-adaptive by carrier, >0 = manual streams)
    #[serde(default)]
    pub meta_download_cap: usize, // 0 = follow carrier recommended cap; >0 = custom cap override
    #[serde(default)]
    pub meta_upload_streams: usize, // Metadata upload streams (0 = auto-adaptive by writable carrier, >0 = manual streams)
    #[serde(default)]
    pub meta_upload_cap: usize, // 0 = follow writable carrier recommended cap; >0 = custom cap override

    pub strm_mode: StrmMode,
    pub cloud_link_type: CloudLinkType,
    #[serde(default)]
    pub cloud_base_url: String,
    #[serde(default)]
    pub cloud_url_suffix: String,
    #[serde(default)]
    pub strm_strip_prefix: String,
    #[serde(default = "default_strm_exts")]
    pub strm_exts: String,
    #[serde(default)]
    pub min_video_size_mb: u64,
    #[serde(default)]
    pub exclude_keywords: String,
    #[serde(default = "default_true")]
    pub skip_bdmv_fragments: bool,
    #[serde(default)]
    pub force_overwrite_strm: bool,

    #[serde(default = "default_true")]
    pub download_missing_meta: bool,
    pub meta_download_source: MetaDownloadSource,
    #[serde(default = "default_meta_exts")]
    pub meta_exts: String,
    pub conflict_policy: MetaConflictPolicy,
    pub local_only_policy: MetaLocalOnlyPolicy,
    #[serde(default = "default_upload_whitelist")]
    pub upload_meta_whitelist: String,

    #[serde(default = "default_true")]
    pub enable_paired_orphan_gc: bool,
    #[serde(default)]
    pub protect_subtitles_on_delete: bool,
    #[serde(default = "default_true")]
    pub clean_empty_folders: bool,
    #[serde(default = "default_true")]
    pub direct_folder_delete_fastpath: bool,

    #[serde(default = "default_true")]
    pub circuit_breaker_enabled: bool,
    #[serde(default = "default_max_delete_count")]
    pub max_delete_count: usize,
    #[serde(default = "default_max_delete_ratio")]
    pub max_delete_ratio: f64,

    pub last_run_at: Option<DateTime<Utc>>,
    pub last_status: String,
}

impl SyncTask {
    /// Returns explicit multi-folder mappings if configured, or falls back to the single-folder fields.
    pub fn effective_mappings(&self) -> Vec<TaskFolderMapping> {
        let valid: Vec<TaskFolderMapping> = self
            .folder_mappings
            .iter()
            .filter(|m| !m.cloud_path.trim().is_empty() || !m.local_mount_path.trim().is_empty())
            .cloned()
            .collect();
        if !valid.is_empty() {
            return valid;
        }
        vec![TaskFolderMapping {
            cloud_path: if self.cloud_monitor_path.trim().is_empty() {
                "/".to_string()
            } else {
                self.cloud_monitor_path.clone()
            },
            cloud_folder_id: self.cloud_monitor_folder_id.clone(),
            strm_sub_dir: String::new(),
            local_mount_path: self.local_mount_root.clone(),
        }]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateStrmPolicy {
    Skip,
    ForceGenerate,
}

impl Default for DuplicateStrmPolicy {
    fn default() -> Self {
        Self::Skip
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateStrmConflict {
    pub rel_path: String,
    /// "duplicate_dir" | "duplicate_file"
    pub conflict_kind: String,
    pub conflict_target: String,
    pub duplicate_count: usize,
    pub skipped: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncExecutionStats {
    pub task_id: String,
    pub task_name: String,
    pub mode: String,
    pub dry_run: bool,
    pub duration_ms: u128,
    pub strm_created: usize,
    pub strm_updated: usize,
    pub strm_deleted: usize,
    pub folders_fast_deleted: usize,
    pub meta_downloaded: usize,
    pub meta_uploaded: usize,
    pub meta_deleted_or_gc: usize,
    pub duplicate_siblings_spared: usize,
    pub wash_upgrades_refreshed: usize,
    pub circuit_breaker_triggered: bool,
    pub pending_approval_id: Option<String>,
    #[serde(default)]
    pub duplicate_conflicts_skipped: usize,
    #[serde(default)]
    pub duplicate_conflicts: Vec<DuplicateStrmConflict>,
    #[serde(default)]
    pub sample_actions: Vec<String>,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownstreamChangeEvent {
    pub action: String,
    pub media_kind: String,
    pub is_dir: bool,
    pub cloud_rel_path: String,
    pub local_path: String,
    pub file_size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingApprovalBatch {
    pub id: String,
    pub task_id: String,
    pub task_name: String,
    pub created_at: DateTime<Utc>,
    pub reason: String,
    pub delete_strm_paths: Vec<String>,
    pub delete_folder_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateNodeBrief {
    pub id: String,
    pub size: i64,
    pub md5_checksum: String,
    pub modified_time: i64,
    pub mime_type: String,
    pub child_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateSiblingGroup {
    pub drive_id: String,
    pub parent_id: String,
    pub parent_path: String,
    pub name: String,
    pub is_dir: bool,
    pub count: usize,
    pub node_ids: Vec<String>,
    /// "dir_duplicate" | "file_identical" | "file_size_mismatch" | "file_has_zero_byte"
    #[serde(default)]
    pub conflict_kind: String,
    #[serde(default)]
    pub nodes: Vec<DuplicateNodeBrief>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DriveDuplicatesSummary {
    pub groups: Vec<DuplicateSiblingGroup>,
    pub total_duplicate_groups: usize,
    pub duplicate_dir_groups: usize,
    pub duplicate_file_identical_groups: usize,
    pub duplicate_file_mismatch_groups: usize,
    pub duplicate_file_zero_groups: usize,
    pub standalone_zero_byte_files: usize,
    pub empty_dirs: usize,
    pub account_read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeMismatchPolicy {
    KeepLargest,
    KeepNewestValid,
    SmartByType,
    RenameKeepAll,
    Skip,
}

impl Default for SizeMismatchPolicy {
    fn default() -> Self {
        Self::KeepLargest
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveDedupeOptions {
    #[serde(default = "default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub path_prefix: String,
    #[serde(default = "default_true")]
    pub merge_duplicate_dirs: bool,
    #[serde(default = "default_true")]
    pub dedupe_identical_files: bool,
    #[serde(default)]
    pub size_mismatch_policy: SizeMismatchPolicy,
    #[serde(default = "default_true")]
    pub clean_zero_byte_files: bool,
    #[serde(default = "default_true")]
    pub clean_empty_dirs: bool,
    /// Optional explicit pool ID for writable accounts; empty = auto-use drive's pool writable accounts or primary account.
    #[serde(default)]
    pub write_pool_id: String,
    /// Write streams for file-level dedupe/trash/rename (0 = auto-adaptive by writable carrier, >0 = manual streams).
    #[serde(default)]
    pub concurrency: usize,
    /// Allow exceeding the empirically recommended write stream cap (e.g. >6 single / >12 pool, hard cap 8/16).
    #[serde(default)]
    pub allow_over_cap: bool,
}

impl Default for DriveDedupeOptions {
    fn default() -> Self {
        Self {
            dry_run: true,
            path_prefix: String::new(),
            merge_duplicate_dirs: true,
            dedupe_identical_files: true,
            size_mismatch_policy: SizeMismatchPolicy::KeepLargest,
            clean_zero_byte_files: true,
            clean_empty_dirs: true,
            write_pool_id: String::new(),
            concurrency: 0,
            allow_over_cap: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DedupeActionItem {
    /// "merge_dir" | "move_child" | "trash_dup_dir" | "trash_identical_file" | "trash_smaller_file" | "trash_zero_file" | "rename_conflict_file" | "trash_empty_dir" | "skip_mismatch"
    pub kind: String,
    pub path: String,
    pub node_id: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DriveDedupeReport {
    pub drive_id: String,
    pub drive_name: String,
    pub dry_run: bool,
    pub duration_ms: u128,
    pub dirs_merged: usize,
    pub children_moved: usize,
    pub duplicate_dirs_trashed: usize,
    pub identical_files_trashed: usize,
    pub mismatch_files_trashed: usize,
    pub mismatch_files_renamed: usize,
    pub mismatch_groups_skipped: usize,
    pub zero_byte_files_trashed: usize,
    pub empty_dirs_trashed: usize,
    pub remaining_duplicate_groups: usize,
    pub actions: Vec<DedupeActionItem>,
    pub errors: Vec<String>,
}

pub fn is_truly_zero_byte_file(node: &CloudNode) -> bool {
    !node.is_dir
        && node.size == 0
        && !node.mime_type.starts_with("application/vnd.google-apps.")
        && node.shortcut_target_id.is_empty()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeLogEvent {
    pub id: u64,
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub scope: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveJob {
    pub id: String,
    /// "task_sync" | "tree_pull" | "drive_inc" | "drive_dedupe" | "workflow"
    pub kind: String,
    pub target_id: String,
    pub target_name: String,
    pub action_label: String,
    pub phase: String,
    pub processed: usize,
    pub total: Option<usize>,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub elapsed_seconds: u64,
    /// "running" | "paused" | "cancelling"
    #[serde(default = "default_job_state")]
    pub state: String,
    #[serde(default)]
    pub can_pause: bool,
    #[serde(default)]
    pub can_cancel: bool,
}

fn default_job_state() -> String {
    "running".to_string()
}

// ============================================================================
// Visual DAG Workflow Orchestration Models
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowErrorPolicy {
    Stop,
    Continue,
}

impl Default for WorkflowErrorPolicy {
    fn default() -> Self {
        Self::Stop
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowNode {
    pub id: String,
    /// Trigger: "trigger_manual" | "trigger_cron" | "trigger_webhook" | "trigger_event"
    /// Control: "condition" | "delay" | "merge"
    /// Core:    "drive_pull_tree" | "drive_incremental" | "drive_dedupe" | "task_sync"
    /// Ext:     "rclone_refresh" | "emby_refresh" | "notify_message" | "http_request"
    pub kind: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub config: serde_json::Value,
    #[serde(default)]
    pub on_error: WorkflowErrorPolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowEdge {
    pub id: String,
    pub source: String,
    /// "out" | "true" | "false"
    #[serde(default = "default_workflow_port")]
    pub source_port: String,
    pub target: String,
}

fn default_workflow_port() -> String {
    "out".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowDefinition {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub webhook_token: String,
    #[serde(default)]
    pub nodes: Vec<WorkflowNode>,
    #[serde(default)]
    pub edges: Vec<WorkflowEdge>,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
    #[serde(default = "Utc::now")]
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub last_run_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowNodeRun {
    pub node_id: String,
    pub label: String,
    pub kind: String,
    /// "success" | "failed" | "skipped"
    pub status: String,
    pub duration_ms: u128,
    pub summary: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub branch_taken: Option<String>,
    #[serde(default)]
    pub strm_created: usize,
    #[serde(default)]
    pub strm_deleted: usize,
    #[serde(default)]
    pub changed_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowRunRecord {
    pub id: String,
    pub workflow_id: String,
    pub workflow_name: String,
    pub trigger_source: String,
    /// "success" | "failed" | "partial"
    pub status: String,
    pub started_at: DateTime<Utc>,
    pub duration_ms: u128,
    #[serde(default)]
    pub node_runs: Vec<WorkflowNodeRun>,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaActivityRecord {
    #[serde(default)]
    pub id: i64,
    pub created_at: String,
    pub task_id: String,
    pub task_name: String,
    /// "added" | "updated" | "deleted" | "folder_deleted" | "spared"
    pub action: String,
    pub media_title: String,
    pub episode_label: String,
    pub file_name: String,
    pub rel_path: String,
    pub file_size: i64,
    pub meta_gc_count: usize,
    #[serde(default)]
    pub poster_url: Option<String>,
    #[serde(default)]
    pub emby_web_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyLibrarySummary {
    pub server_id: String,
    pub server_name: String,
    pub public_host: String,
    pub emby_server_uid: String,
    pub movie_count: i64,
    pub series_count: i64,
    pub episode_count: i64,
    pub libraries: Vec<crate::integrations::EmbyLibraryBrief>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbyPosterItem {
    pub server_id: String,
    pub server_name: String,
    pub emby_server_uid: String,
    pub item_id: String,
    pub name: String,
    pub item_type: String,
    pub year: Option<i64>,
    pub rating: Option<f64>,
    pub child_count: Option<i64>,
    pub library_id: String,
    pub library_name: String,
    pub date_created: String,
    pub has_primary_image: bool,
    pub poster_url: Option<String>,
    pub emby_web_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardMediaResp {
    pub emby_connected: bool,
    pub emby_summaries: Vec<EmbyLibrarySummary>,
    pub latest_items: Vec<EmbyPosterItem>,
    pub recent_added: Vec<MediaActivityRecord>,
    pub recent_deleted: Vec<MediaActivityRecord>,
    pub today_added_count: usize,
    pub today_deleted_count: usize,
}

/// Parses a relative STRM/video path like
/// `BanG.Dream!.YUME∞MITA (2026)/Season 1/BanG.Dream!.YUME∞MITA S01E13 1080p.mkv`
/// into `(media_title, episode_label, file_name)`.
pub fn parse_media_title_and_episode(rel_path: &str) -> (String, String, String) {
    let norm = rel_path.replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let file_name = parts.last().copied().unwrap_or("").to_string();
    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&file_name)
        .to_string();

    // Pick series/movie folder name (skip `Season N` / `Specials` / pure 4-digit year folder like `1905`)
    let mut folder_title = String::new();
    for seg in parts.iter().take(parts.len().saturating_sub(1)).rev() {
        let low = seg.to_lowercase();
        let is_season = low.starts_with("season")
            || low.starts_with("special")
            || low == "sp"
            || low == "ova"
            || (seg.starts_with('S') && seg.len() <= 3 && seg[1..].chars().all(|c| c.is_ascii_digit()));
        let is_year_only = seg.len() == 4 && seg.chars().all(|c| c.is_ascii_digit());
        if !is_season && !is_year_only {
            folder_title = seg.to_string();
            break;
        }
    }
    let raw_title = if folder_title.is_empty() {
        stem.clone()
    } else {
        folder_title
    };
    // Strip trailing ` (2026)` year tag for cleaner display & Emby title matching
    let clean_title = strip_trailing_year_tag(&raw_title);

    // Extract SxxExx / Exx / quality tag from filename stem
    let ep_label = extract_episode_badge(&stem);
    (clean_title, ep_label, file_name)
}

fn strip_trailing_year_tag(s: &str) -> String {
    let t = s.trim();
    if t.ends_with(')') && t.len() > 7 {
        if let Some(pos) = t.rfind('(') {
            let inside = &t[pos + 1..t.len() - 1];
            if inside.len() == 4 && inside.chars().all(|c| c.is_ascii_digit()) {
                return t[..pos].trim().to_string();
            }
        }
    }
    t.to_string()
}

fn extract_episode_badge(stem: &str) -> String {
    let bytes = stem.as_bytes();
    let mut found_ep = String::new();
    for i in 0..bytes.len() {
        if (bytes[i] == b'S' || bytes[i] == b's') && i + 4 < bytes.len() {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < bytes.len() && (bytes[j] == b'E' || bytes[j] == b'e') {
                let mut k = j + 1;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > j + 1 {
                    found_ep = stem[i..k].to_uppercase();
                    break;
                }
            }
        }
    }
    let lower = stem.to_lowercase();
    let quality = if lower.contains("2160p") || lower.contains("4k") {
        "2160p"
    } else if lower.contains("1080p") {
        "1080p"
    } else if lower.contains("720p") {
        "720p"
    } else {
        ""
    };
    match (found_ep.is_empty(), quality.is_empty()) {
        (false, false) => format!("{} · {}", found_ep, quality),
        (false, true) => found_ep,
        (true, false) => quality.to_string(),
        (true, true) => String::new(),
    }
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
}
