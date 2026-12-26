use super::common::{redacted_secret_str, PathRule, RegexMappingRule};
use serde::{Deserialize, Serialize};
use std::fmt;

fn default_rclone_endpoint() -> String {
    "/vfs/refresh".to_string()
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "super::common::is_false")]
    pub clear_password: bool,
    #[serde(default = "super::common::default_timeout_60")]
    pub timeout_seconds: u64,
    #[serde(default = "crate::models::default_true")]
    pub wait_sync: bool,
    #[serde(default)]
    pub mappings: Vec<PathRule>,
    #[serde(default)]
    pub regex_mappings: Vec<RegexMappingRule>,
}

impl fmt::Debug for RcloneTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RcloneTarget")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("enabled", &self.enabled)
            .field("host", &self.host)
            .field("endpoint", &self.endpoint)
            .field("username", &self.username)
            .field("password", &redacted_secret_str(&self.password))
            .field("clear_password", &self.clear_password)
            .field("timeout_seconds", &self.timeout_seconds)
            .field("wait_sync", &self.wait_sync)
            .field("mappings", &self.mappings)
            .field("regex_mappings", &self.regex_mappings)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlistTarget {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub host: String,
    #[serde(default)]
    pub token: String,
    #[serde(default = "super::common::default_timeout_60")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub mappings: Vec<PathRule>,
    #[serde(default)]
    pub regex_mappings: Vec<RegexMappingRule>,
}

impl fmt::Debug for AlistTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AlistTarget")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("enabled", &self.enabled)
            .field("host", &self.host)
            .field("token", &redacted_secret_str(&self.token))
            .field("timeout_seconds", &self.timeout_seconds)
            .field("mappings", &self.mappings)
            .field("regex_mappings", &self.regex_mappings)
            .finish()
    }
}
