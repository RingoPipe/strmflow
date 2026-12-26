use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
