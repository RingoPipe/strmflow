use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GoogleAuthType {
    #[default]
    #[serde(rename = "oauth", alias = "o_auth", alias = "oauth2")]
    OAuth,
    ServiceAccount,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleAccount {
    pub id: String,
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub auth_type: GoogleAuthType,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub sa_private_key: String,
    #[serde(default)]
    pub sa_project_id: String,
    #[serde(default)]
    pub sa_token_uri: String,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default = "super::default_true")]
    pub enabled: bool,
    #[serde(default = "super::default_true")]
    pub read_only_lock: bool,
    #[serde(default)]
    pub oauth_scopes: String,
    pub created_at: DateTime<Utc>,
}

pub const DEFAULT_GOOGLE_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
pub const TRUSTED_GOOGLE_TOKEN_URIS: &[&str] = &[
    DEFAULT_GOOGLE_TOKEN_URI,
    "https://accounts.google.com/o/oauth2/token",
];

/// Validates a Google Service Account `token_uri`.
///
/// Permits only an empty/whitespace string (which defaults to `DEFAULT_GOOGLE_TOKEN_URI`)
/// or an exact match against `TRUSTED_GOOGLE_TOKEN_URIS`.
pub fn validate_google_token_uri(raw: &str) -> Result<&str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_GOOGLE_TOKEN_URI);
    }
    if TRUSTED_GOOGLE_TOKEN_URIS.contains(&trimmed) {
        return Ok(trimmed);
    }
    Err(format!(
        "Disallowed Service Account token_uri '{}': only {} are permitted",
        trimmed,
        TRUSTED_GOOGLE_TOKEN_URIS.join(" or ")
    ))
}

impl GoogleAccount {
    pub fn is_service_account(&self) -> bool {
        self.auth_type == GoogleAuthType::ServiceAccount
    }

    pub fn effective_token_uri(&self) -> &str {
        let u = self.sa_token_uri.trim();
        if u.is_empty() {
            DEFAULT_GOOGLE_TOKEN_URI
        } else {
            u
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PoolScheduleStrategy {
    #[default]
    LeastInflight,
    RoundRobin,
    Failover,
}

fn default_pool_concurrency() -> usize {
    4
}
fn default_pool_cooldown() -> u64 {
    15
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountPool {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub strategy: PoolScheduleStrategy,
    #[serde(default = "default_pool_concurrency")]
    pub max_concurrency: usize,
    #[serde(default = "default_pool_cooldown")]
    pub cooldown_base_secs: u64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountHealthSnapshot {
    pub account_id: String,
    /// "healthy" | "restricted" | "cooling" | "dead" | "disabled"
    pub status: String,
    pub inflight: usize,
    pub total_requests: u64,
    pub total_errors: u64,
    pub avg_latency_ms: u64,
    pub consecutive_failures: u32,
    pub cooldown_remaining_secs: u64,
    pub dead_reason: Option<String>,
    pub denied_drives: Vec<String>,
    #[serde(default)]
    pub write_denied_drives: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountDriveRole {
    pub account_id: String,
    pub drive_id: String,
    /// "manager" | "content_manager" | "contributor" | "commenter" | "viewer" | "no_access" | "error"
    pub role: String,
    #[serde(default)]
    pub can_read: bool,
    #[serde(default)]
    pub can_upload: bool,
    #[serde(default)]
    pub can_trash_move: bool,
    #[serde(default)]
    pub error: String,
    pub checked_at: DateTime<Utc>,
}
