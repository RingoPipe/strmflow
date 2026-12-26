use super::common::{redacted_secret_str, PathRule};
use serde::{Deserialize, Serialize};
use std::fmt;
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

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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

impl fmt::Debug for EmbyServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbyServerConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("server_type", &self.server_type)
            .field("enabled", &self.enabled)
            .field("host", &self.host)
            .field("public_host", &self.public_host)
            .field("api_key", &redacted_secret_str(&self.api_key))
            .field("time_delay", &self.time_delay)
            .field("refresh_on_strm", &self.refresh_on_strm)
            .field("refresh_on_metadata", &self.refresh_on_metadata)
            .field("refresh_on_wash", &self.refresh_on_wash)
            .field(
                "sync_subtitles_via_strm_assistant",
                &self.sync_subtitles_via_strm_assistant,
            )
            .field("path_mappings", &self.path_mappings)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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

impl fmt::Debug for EmbyWebhookPluginConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbyWebhookPluginConfig")
            .field(
                "callback_secret",
                &redacted_secret_str(&self.callback_secret),
            )
            .field(
                "push_library_new_to_notify",
                &self.push_library_new_to_notify,
            )
            .field("sync_delete_enabled", &self.sync_delete_enabled)
            .field("sync_delete_exclude_dirs", &self.sync_delete_exclude_dirs)
            .finish()
    }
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
