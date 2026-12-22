use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TelegramTopicRouting {
    #[serde(default)]
    pub chat_id: String,
    #[serde(default)]
    pub message_thread_id: Option<i64>,
    #[serde(default)]
    pub disable_notification: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TelegramInlineButtonTemplate {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub style: String, // "" | "primary" | "success" | "danger"
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TelegramSavedTemplate {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub event: String,
    #[serde(default)]
    pub standard_template: String,
    #[serde(default)]
    pub rich_html: String,
    #[serde(default)]
    pub inline_buttons: Option<Vec<Vec<TelegramInlineButtonTemplate>>>,
}

fn default_telegram_parse_mode() -> String {
    "html".to_string()
}

fn default_telegram_preset() -> String {
    "compact".to_string()
}

fn default_emby_poster_style() -> String {
    "backdrop".to_string()
}

fn default_emby_aggregate_window_secs() -> u64 {
    5
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramChannelConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default)]
    pub chat_id: String,
    #[serde(default)]
    pub user_whitelist: String,
    #[serde(default = "super::default_true")]
    pub use_google_proxy: bool,
    #[serde(default = "super::default_true")]
    pub notify_realtime_strm: bool,
    #[serde(default = "super::default_true")]
    pub notify_sync_task: bool,
    #[serde(default = "super::default_true")]
    pub notify_circuit_breaker: bool,
    #[serde(default = "super::default_true")]
    pub notify_emby_event: bool,
    #[serde(default)]
    pub filter_words: String,
    #[serde(default)]
    pub api_base_url: String,
    #[serde(default)]
    pub message_thread_id: Option<i64>,
    #[serde(default)]
    pub disable_notification: bool,
    #[serde(default)]
    pub protect_content: bool,
    #[serde(default = "super::default_true")]
    pub enable_inline_buttons: bool,
    #[serde(default = "default_telegram_parse_mode")]
    pub parse_mode: String,
    #[serde(default = "default_telegram_preset")]
    pub template_preset: String,
    #[serde(default = "default_emby_poster_style")]
    pub emby_poster_style: String, // "backdrop" | "poster"
    #[serde(default)]
    pub tmdb_api_key: String,
    #[serde(default)]
    pub clear_tmdb_api_key: bool,
    #[serde(default)]
    pub custom_templates: HashMap<String, String>,
    #[serde(default)]
    pub custom_rich_templates: HashMap<String, String>,
    #[serde(default)]
    pub custom_inline_buttons: HashMap<String, Vec<Vec<TelegramInlineButtonTemplate>>>,
    #[serde(default)]
    pub saved_templates: Vec<TelegramSavedTemplate>,
    #[serde(default)]
    pub active_template_ids: HashMap<String, String>,
    #[serde(default = "default_emby_aggregate_window_secs")]
    pub emby_aggregate_window_secs: u64,
    #[serde(default)]
    pub category_routes: HashMap<String, TelegramTopicRouting>,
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
            api_base_url: String::new(),
            message_thread_id: None,
            disable_notification: false,
            protect_content: false,
            enable_inline_buttons: true,
            parse_mode: default_telegram_parse_mode(),
            template_preset: default_telegram_preset(),
            emby_poster_style: default_emby_poster_style(),
            tmdb_api_key: String::new(),
            clear_tmdb_api_key: false,
            custom_templates: HashMap::new(),
            custom_rich_templates: HashMap::new(),
            custom_inline_buttons: HashMap::new(),
            saved_templates: Vec::new(),
            active_template_ids: HashMap::new(),
            emby_aggregate_window_secs: default_emby_aggregate_window_secs(),
            category_routes: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default = "super::default_true")]
    pub notify_realtime_strm: bool,
    #[serde(default = "super::default_true")]
    pub notify_sync_task: bool,
    #[serde(default = "super::default_true")]
    pub notify_circuit_breaker: bool,
    #[serde(default = "super::default_true")]
    pub notify_emby_event: bool,
    #[serde(default)]
    pub filter_words: String,
    #[serde(default = "default_wechat_msg_type")]
    pub msg_type: String, // "auto" | "markdown" | "news" | "text"
    #[serde(default)]
    pub default_pic_url: String,
    #[serde(default)]
    pub default_link_url: String,
}

fn default_wechat_mode() -> String {
    "app".to_string()
}
fn default_wechat_msg_type() -> String {
    "auto".to_string()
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
            msg_type: default_wechat_msg_type(),
            default_pic_url: String::new(),
            default_link_url: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathRule {
    pub from_prefix: String,
    pub to_prefix: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default = "super::default_true")]
    pub wait_sync: bool,
    #[serde(default)]
    pub mappings: Vec<PathRule>,
    #[serde(default)]
    pub regex_mappings: Vec<RegexMappingRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbyServerConfig {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub host: String,
    #[serde(default)]
    pub public_host: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_delay_1")]
    pub time_delay: u64,
    #[serde(default = "super::default_true")]
    pub refresh_on_strm: bool,
    #[serde(default = "super::default_true")]
    pub refresh_on_metadata: bool,
    #[serde(default = "super::default_true")]
    pub refresh_on_wash: bool,
    #[serde(default)]
    pub sync_subtitles_via_strm_assistant: bool,
    #[serde(default)]
    pub path_mappings: Vec<PathRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbyWebhookPluginConfig {
    #[serde(default)]
    pub callback_secret: String,
    #[serde(default = "super::default_true")]
    pub push_library_new_to_notify: bool,
    #[serde(default)]
    pub sync_delete_enabled: bool,
    #[serde(default)]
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookFormat {
    #[default]
    NativeJson,
    Clouddrive2Compat,
    CustomTemplate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default)]
    pub format: WebhookFormat,
    #[serde(default = "super::default_true")]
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

fn default_mp_timeout_secs() -> u64 {
    3
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MoviePilotConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_api_key: bool,
    #[serde(default)]
    pub movie_rename_format: String,
    #[serde(default)]
    pub tv_rename_format: String,
    #[serde(default)]
    pub enable_recognize_fallback: bool,
    #[serde(default = "default_mp_timeout_secs")]
    pub timeout_seconds: u64,
}

impl Default for MoviePilotConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            api_key: String::new(),
            clear_api_key: false,
            movie_rename_format: String::new(),
            tv_rename_format: String::new(),
            enable_recognize_fallback: false,
            timeout_seconds: default_mp_timeout_secs(),
        }
    }
}
