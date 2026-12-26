use super::common::redacted_secret_str;
use serde::{Deserialize, Serialize};
use std::fmt;

fn default_mp_timeout_secs() -> u64 {
    3
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MoviePilotConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default, skip_serializing_if = "super::common::is_false")]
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

impl fmt::Debug for MoviePilotConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MoviePilotConfig")
            .field("enabled", &self.enabled)
            .field("host", &self.host)
            .field("api_key", &redacted_secret_str(&self.api_key))
            .field("clear_api_key", &self.clear_api_key)
            .field("movie_rename_format", &self.movie_rename_format)
            .field("tv_rename_format", &self.tv_rename_format)
            .field("enable_recognize_fallback", &self.enable_recognize_fallback)
            .field("timeout_seconds", &self.timeout_seconds)
            .finish()
    }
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
