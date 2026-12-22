use super::common::{PathRule, RegexMappingRule};
use serde::{Deserialize, Serialize};

fn default_rclone_endpoint() -> String {
    "/vfs/refresh".to_string()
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
