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
    #[serde(default = "Utc::now")]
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
        "不允许的 Service Account token_uri '{}'：仅允许 {}",
        trimmed,
        TRUSTED_GOOGLE_TOKEN_URIS.join(" 或 ")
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
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountHealthSnapshot {
    pub account_id: String,
    /// "healthy" | "restricted" | "cooling" | "dead" | "disabled"
    pub status: String,
    #[serde(default)]
    pub inflight: usize,
    #[serde(default)]
    pub total_requests: u64,
    #[serde(default)]
    pub total_errors: u64,
    #[serde(default)]
    pub avg_latency_ms: u64,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub cooldown_remaining_secs: u64,
    #[serde(default)]
    pub dead_reason: Option<String>,
    #[serde(default)]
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
    #[serde(default = "Utc::now")]
    pub checked_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_google_auth_type_aliases_roundtrip_and_unknown_rejection() {
        assert_eq!(GoogleAuthType::default(), GoogleAuthType::OAuth);
        for raw in ["\"oauth\"", "\"o_auth\"", "\"oauth2\""] {
            let parsed: GoogleAuthType = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, GoogleAuthType::OAuth);
        }
        assert_eq!(
            serde_json::from_str::<GoogleAuthType>("\"service_account\"").unwrap(),
            GoogleAuthType::ServiceAccount
        );
        assert!(serde_json::from_str::<GoogleAuthType>("\"api_key\"").is_err());
    }

    #[test]
    fn test_validate_google_token_uri_boundaries() {
        assert_eq!(validate_google_token_uri(""), Ok(DEFAULT_GOOGLE_TOKEN_URI));
        assert_eq!(
            validate_google_token_uri("  \t\n "),
            Ok(DEFAULT_GOOGLE_TOKEN_URI)
        );
        assert_eq!(
            validate_google_token_uri("  https://oauth2.googleapis.com/token  "),
            Ok("https://oauth2.googleapis.com/token")
        );
        assert_eq!(
            validate_google_token_uri("https://accounts.google.com/o/oauth2/token"),
            Ok("https://accounts.google.com/o/oauth2/token")
        );

        for untrusted in [
            "http://oauth2.googleapis.com/token",
            "https://oauth2.googleapis.com/token/",
            "https://oauth2.googleapis.com/token?next=evil",
            "https://oauth2.googleapis.com/token#frag",
            "https://oauth2.googleapis.com.evil.example/token",
            "https://OAUTH2.GOOGLEAPIS.COM/token",
            "ftp://oauth2.googleapis.com/token",
        ] {
            assert!(
                validate_google_token_uri(untrusted).is_err(),
                "expected untrusted token_uri '{untrusted}' to be rejected"
            );
        }
    }

    #[test]
    fn test_google_account_legacy_partial_json_and_helpers() {
        let legacy: GoogleAccount = serde_json::from_str(
            r#"{
                "id": "sa-1",
                "name": "SA One",
                "email": "sa@proj.iam.gserviceaccount.com",
                "auth_type": "service_account",
                "sa_token_uri": "   "
            }"#,
        )
        .unwrap();
        assert!(legacy.is_service_account());
        assert!(legacy.enabled);
        assert!(legacy.read_only_lock);
        assert_eq!(legacy.effective_token_uri(), DEFAULT_GOOGLE_TOKEN_URI);

        let custom: GoogleAccount = serde_json::from_str(
            r#"{
                "id": "sa-2",
                "name": "SA Two",
                "email": "sa2@proj.iam.gserviceaccount.com",
                "auth_type": "service_account",
                "sa_token_uri": "  https://accounts.google.com/o/oauth2/token  "
            }"#,
        )
        .unwrap();
        assert_eq!(
            custom.effective_token_uri(),
            "https://accounts.google.com/o/oauth2/token"
        );
    }

    #[test]
    fn test_pool_strategy_and_legacy_partial_json_defaults() {
        assert_eq!(
            PoolScheduleStrategy::default(),
            PoolScheduleStrategy::LeastInflight
        );
        for (raw, expected) in [
            ("\"least_inflight\"", PoolScheduleStrategy::LeastInflight),
            ("\"round_robin\"", PoolScheduleStrategy::RoundRobin),
            ("\"failover\"", PoolScheduleStrategy::Failover),
        ] {
            let parsed: PoolScheduleStrategy = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), raw);
        }
        assert!(serde_json::from_str::<PoolScheduleStrategy>("\"random\"").is_err());

        let pool: AccountPool =
            serde_json::from_str(r#"{"id":"pool-1","name":"Main Pool"}"#).unwrap();
        assert_eq!(pool.strategy, PoolScheduleStrategy::LeastInflight);
        assert_eq!(pool.max_concurrency, 4);
        assert_eq!(pool.cooldown_base_secs, 15);
        assert!(pool.account_ids.is_empty());
        assert!(pool.description.is_empty());

        let snap: AccountHealthSnapshot =
            serde_json::from_str(r#"{"account_id":"acc-1","status":"healthy"}"#).unwrap();
        assert_eq!(snap.inflight, 0);
        assert_eq!(snap.total_requests, 0);
        assert!(snap.dead_reason.is_none());
        assert!(snap.denied_drives.is_empty());
        assert!(snap.write_denied_drives.is_empty());

        let role: AccountDriveRole =
            serde_json::from_str(r#"{"account_id":"acc-1","drive_id":"drv-1","role":"viewer"}"#)
                .unwrap();
        assert!(!role.can_read);
        assert!(!role.can_upload);
        assert!(!role.can_trash_move);
        assert!(role.error.is_empty());
    }
}
