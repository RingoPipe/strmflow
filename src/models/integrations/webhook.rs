use super::common::{redacted_secret_str, PathRule, RedactedHeaders, RegexMappingRule};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookFormat {
    #[default]
    NativeJson,
    Clouddrive2Compat,
    CustomTemplate,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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

impl fmt::Debug for OutboundWebhookConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutboundWebhookConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("enabled", &self.enabled)
            .field("url", &self.url)
            .field("timeout_seconds", &self.timeout_seconds)
            .field("secret", &redacted_secret_str(&self.secret))
            .field("clear_secret", &self.clear_secret)
            .field("format", &self.format)
            .field("notify_unmatched", &self.notify_unmatched)
            .field("expand_folder_delete", &self.expand_folder_delete)
            .field("headers", &RedactedHeaders(&self.headers))
            .field("custom_body_template", &self.custom_body_template)
            .field("path_mappings", &self.path_mappings)
            .field("regex_mappings", &self.regex_mappings)
            .finish()
    }
}
