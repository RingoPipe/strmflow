use super::common::PathRule;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn default_delay_1() -> u64 {
    1
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaServerType {
    #[default]
    Emby,
    Jellyfin,
}

impl MediaServerType {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Emby => "Emby",
            Self::Jellyfin => "Jellyfin",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbyServerConfig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub server_type: MediaServerType,
    pub enabled: bool,
    pub host: String,
    #[serde(default)]
    pub public_host: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_delay_1")]
    pub time_delay: u64,
    #[serde(default = "crate::models::default_true")]
    pub refresh_on_strm: bool,
    #[serde(default = "crate::models::default_true")]
    pub refresh_on_metadata: bool,
    #[serde(default = "crate::models::default_true")]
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
    #[serde(default = "crate::models::default_true")]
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
