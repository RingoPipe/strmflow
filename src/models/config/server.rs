use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default)]
    pub public_url: String,
    #[serde(default)]
    pub oauth_redirect_uri: String,
    #[serde(default = "default_gd_webhook_path")]
    pub gd_webhook_path: String,
    #[serde(default)]
    pub gd_webhook_secret: String,
    #[serde(default)]
    pub restrict_to_domain: bool,
    #[serde(default)]
    pub ssl_enabled: bool,
    #[serde(default)]
    pub ssl_cert_path: String,
    #[serde(default)]
    pub ssl_key_path: String,
    #[serde(default = "default_debounce")]
    pub debounce_seconds: u64,
    #[serde(default = "default_rclone_wait")]
    pub rclone_wait_seconds: u64,
    #[serde(default = "default_fallback_poll")]
    pub fallback_poll_minutes: u64,
    #[serde(default = "crate::models::default_true")]
    pub metrics_enabled: bool,
    #[serde(default)]
    pub metrics_token: String,
    #[serde(default = "crate::models::default_true")]
    pub metrics_loopback_only: bool,
    #[serde(default)]
    pub block_private_outbound: bool,
    #[serde(default)]
    pub outbound_allowlist: Vec<String>,
    #[serde(default = "default_brand_icon")]
    pub brand_icon: String,
}

pub const DEFAULT_BRAND_ICON: &str = "swiss-cobalt";

pub fn normalize_brand_icon(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed {
        "split-s" | "kinetic-play" | "swiss-cobalt" | "monochrome-loop" => trimmed.to_string(),
        _ => DEFAULT_BRAND_ICON.to_string(),
    }
}

fn default_brand_icon() -> String {
    DEFAULT_BRAND_ICON.to_string()
}

fn default_gd_webhook_path() -> String {
    "/gd-webhook".to_string()
}
fn default_debounce() -> u64 {
    5
}
fn default_rclone_wait() -> u64 {
    5
}
fn default_fallback_poll() -> u64 {
    15
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            public_url: String::new(),
            oauth_redirect_uri: String::new(),
            gd_webhook_path: default_gd_webhook_path(),
            gd_webhook_secret: Uuid::new_v4().simple().to_string(),
            restrict_to_domain: false,
            ssl_enabled: false,
            ssl_cert_path: String::new(),
            ssl_key_path: String::new(),
            debounce_seconds: default_debounce(),
            rclone_wait_seconds: default_rclone_wait(),
            fallback_poll_minutes: default_fallback_poll(),
            metrics_enabled: true,
            metrics_token: String::new(),
            metrics_loopback_only: true,
            block_private_outbound: false,
            outbound_allowlist: Vec::new(),
            brand_icon: default_brand_icon(),
        }
    }
}
