use super::common::redacted_secret_str;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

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

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramChannelConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub bot_token: String,
    #[serde(default)]
    pub chat_id: String,
    #[serde(default)]
    pub user_whitelist: String,
    #[serde(default = "crate::models::default_true")]
    pub use_google_proxy: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_realtime_strm: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_sync_task: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_circuit_breaker: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_emby_event: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_system_health: bool,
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
    #[serde(default = "crate::models::default_true")]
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

impl fmt::Debug for TelegramChannelConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelegramChannelConfig")
            .field("enabled", &self.enabled)
            .field("bot_token", &redacted_secret_str(&self.bot_token))
            .field("chat_id", &self.chat_id)
            .field("user_whitelist", &self.user_whitelist)
            .field("use_google_proxy", &self.use_google_proxy)
            .field("notify_realtime_strm", &self.notify_realtime_strm)
            .field("notify_sync_task", &self.notify_sync_task)
            .field("notify_circuit_breaker", &self.notify_circuit_breaker)
            .field("notify_emby_event", &self.notify_emby_event)
            .field("notify_system_health", &self.notify_system_health)
            .field("filter_words", &self.filter_words)
            .field("api_base_url", &self.api_base_url)
            .field("message_thread_id", &self.message_thread_id)
            .field("disable_notification", &self.disable_notification)
            .field("protect_content", &self.protect_content)
            .field("enable_inline_buttons", &self.enable_inline_buttons)
            .field("parse_mode", &self.parse_mode)
            .field("template_preset", &self.template_preset)
            .field("emby_poster_style", &self.emby_poster_style)
            .field("tmdb_api_key", &redacted_secret_str(&self.tmdb_api_key))
            .field("clear_tmdb_api_key", &self.clear_tmdb_api_key)
            .field("custom_templates", &self.custom_templates)
            .field("custom_rich_templates", &self.custom_rich_templates)
            .field("custom_inline_buttons", &self.custom_inline_buttons)
            .field("saved_templates", &self.saved_templates)
            .field("active_template_ids", &self.active_template_ids)
            .field(
                "emby_aggregate_window_secs",
                &self.emby_aggregate_window_secs,
            )
            .field("category_routes", &self.category_routes)
            .finish()
    }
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
            notify_system_health: true,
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
