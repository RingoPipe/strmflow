use super::common::{PathRule, RegexMappingRule};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
    #[serde(default = "super::common::default_timeout_60")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub secret: String,
    #[serde(default, skip_serializing_if = "super::common::is_false")]
    pub clear_secret: bool,
    #[serde(default)]
    pub format: WebhookFormat,
    #[serde(default = "crate::models::default_true")]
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
