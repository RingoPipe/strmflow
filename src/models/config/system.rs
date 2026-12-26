use super::redacted_secret_str;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateConfig {
    /// "auto" (follow active deployment channel) | "stable" | "dev"
    #[serde(default = "default_update_channel")]
    pub channel: String,
    #[serde(default = "crate::models::default_true")]
    pub auto_check_enabled: bool,
    #[serde(default = "default_update_check_interval_hours")]
    pub check_interval_hours: u64,
    #[serde(default)]
    pub auto_update_enabled: bool,
    #[serde(default = "crate::models::default_true")]
    pub notify_on_new_version: bool,
    #[serde(default)]
    pub watchtower_url: String,
    #[serde(default)]
    pub watchtower_token: String,
    #[serde(default)]
    pub clear_watchtower_token: bool,
}

impl fmt::Debug for UpdateConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateConfig")
            .field("channel", &self.channel)
            .field("auto_check_enabled", &self.auto_check_enabled)
            .field("check_interval_hours", &self.check_interval_hours)
            .field("auto_update_enabled", &self.auto_update_enabled)
            .field("notify_on_new_version", &self.notify_on_new_version)
            .field("watchtower_url", &self.watchtower_url)
            .field(
                "watchtower_token",
                &redacted_secret_str(&self.watchtower_token),
            )
            .field("clear_watchtower_token", &self.clear_watchtower_token)
            .finish()
    }
}

fn default_update_channel() -> String {
    "auto".to_string()
}

fn default_update_check_interval_hours() -> u64 {
    6
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            channel: default_update_channel(),
            auto_check_enabled: true,
            check_interval_hours: default_update_check_interval_hours(),
            auto_update_enabled: false,
            notify_on_new_version: true,
            watchtower_url: String::new(),
            watchtower_token: String::new(),
            clear_watchtower_token: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggingConfig {
    #[serde(default = "default_log_level")]
    pub log_level: String, // "quiet" | "info" | "debug"
    #[serde(default = "crate::models::default_true")]
    pub log_save_enabled: bool,
    #[serde(default = "default_log_dir")]
    pub log_dir: String,
    #[serde(default = "default_log_max_size_mb")]
    pub log_max_size_mb: u64,
    #[serde(default = "crate::models::default_true")]
    pub cleanup_enabled: bool,
    #[serde(default = "default_log_retention_days")]
    pub retention_days: u64,
    #[serde(default = "default_log_cleanup_cron")]
    pub cleanup_cron: String,
}

fn default_log_level() -> String {
    "info".to_string()
}
fn default_log_dir() -> String {
    "./logs".to_string()
}
fn default_log_max_size_mb() -> u64 {
    10
}
fn default_log_retention_days() -> u64 {
    7
}
fn default_log_cleanup_cron() -> String {
    "0 3 * * *".to_string()
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            log_level: default_log_level(),
            log_save_enabled: true,
            log_dir: default_log_dir(),
            log_max_size_mb: default_log_max_size_mb(),
            cleanup_enabled: true,
            retention_days: default_log_retention_days(),
            cleanup_cron: default_log_cleanup_cron(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthMonitorConfig {
    #[serde(default = "default_mount_probe_interval_secs")]
    pub mount_probe_interval_secs: u64,
    #[serde(default = "default_alert_cooldown_secs")]
    pub alert_cooldown_secs: u64,
    #[serde(default = "default_pool_healthy_ratio_threshold")]
    pub pool_healthy_ratio_threshold: f64,
    #[serde(default = "default_watch_expiry_warn_hours")]
    pub watch_expiry_warn_hours: u64,
}

fn default_mount_probe_interval_secs() -> u64 {
    300
}

fn default_alert_cooldown_secs() -> u64 {
    900
}

fn default_pool_healthy_ratio_threshold() -> f64 {
    0.5
}

fn default_watch_expiry_warn_hours() -> u64 {
    12
}

impl Default for HealthMonitorConfig {
    fn default() -> Self {
        Self {
            mount_probe_interval_secs: default_mount_probe_interval_secs(),
            alert_cooldown_secs: default_alert_cooldown_secs(),
            pool_healthy_ratio_threshold: default_pool_healthy_ratio_threshold(),
            watch_expiry_warn_hours: default_watch_expiry_warn_hours(),
        }
    }
}
