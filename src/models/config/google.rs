use super::redacted_secret_str;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct GoogleGlobalConfig {
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default = "default_qps")]
    pub qps_limit: f64,
    #[serde(default = "default_list_delay_ms")]
    pub list_delay_ms: u64,
    #[serde(default = "default_personal_name")]
    pub personal_drive_alias: String,
}

fn redacted_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match url::Url::parse(trimmed) {
        Ok(mut parsed) => {
            if parsed.cannot_be_a_base() {
                return if trimmed.contains('@') {
                    "[REDACTED]".to_string()
                } else {
                    trimmed.to_string()
                };
            }
            if parsed.password().is_none() && parsed.username().is_empty() {
                return trimmed.to_string();
            }
            if parsed.set_password(None).is_err() || parsed.set_username("").is_err() {
                return "[REDACTED]".to_string();
            }
            let mut out = parsed.to_string();
            if !trimmed.ends_with('/')
                && parsed.path() == "/"
                && parsed.query().is_none()
                && parsed.fragment().is_none()
                && out.ends_with('/')
            {
                out.pop();
            }
            let scheme_prefix = format!("{}://", parsed.scheme());
            if let Some(rest) = out.strip_prefix(&scheme_prefix) {
                format!("{scheme_prefix}[REDACTED]@{rest}")
            } else {
                "[REDACTED]".to_string()
            }
        }
        Err(_) => "[REDACTED]".to_string(),
    }
}

impl fmt::Debug for GoogleGlobalConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleGlobalConfig")
            .field("proxy_url", &redacted_proxy_url(&self.proxy_url))
            .field("qps_limit", &self.qps_limit)
            .field("list_delay_ms", &self.list_delay_ms)
            .field("personal_drive_alias", &self.personal_drive_alias)
            .finish()
    }
}

fn default_qps() -> f64 {
    4.0
}
fn default_list_delay_ms() -> u64 {
    250
}
fn default_personal_name() -> String {
    "我的云端硬盘".to_string()
}

impl Default for GoogleGlobalConfig {
    fn default() -> Self {
        Self {
            proxy_url: String::new(),
            qps_limit: default_qps(),
            list_delay_ms: default_list_delay_ms(),
            personal_drive_alias: default_personal_name(),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthAppDraft {
    #[serde(default)]
    pub account_remark: String,
    #[serde(default)]
    pub reuse_account_id: String,
    #[serde(default)]
    pub target_account_id: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default = "default_redirect_uri")]
    pub redirect_uri: String,
    #[serde(default = "default_scope_mode")]
    pub scope_mode: String, // "readonly" | "readwrite" | "gcp_sa_builder" | "org_group_admin" | "full_admin_all"
    #[serde(default)]
    pub custom_scopes: Vec<String>,
    #[serde(default)]
    pub login_hint: String,
}

impl fmt::Debug for OAuthAppDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthAppDraft")
            .field("account_remark", &self.account_remark)
            .field("reuse_account_id", &self.reuse_account_id)
            .field("target_account_id", &self.target_account_id)
            .field("client_id", &self.client_id)
            .field("client_secret", &redacted_secret_str(&self.client_secret))
            .field("redirect_uri", &self.redirect_uri)
            .field("scope_mode", &self.scope_mode)
            .field("custom_scopes", &self.custom_scopes)
            .field("login_hint", &self.login_hint)
            .finish()
    }
}

fn default_redirect_uri() -> String {
    "http://127.0.0.1:8686/api/oauth/callback".to_string()
}
fn default_scope_mode() -> String {
    "readonly".to_string()
}

impl Default for OAuthAppDraft {
    fn default() -> Self {
        Self {
            account_remark: "Google 主账号".to_string(),
            reuse_account_id: String::new(),
            target_account_id: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            redirect_uri: default_redirect_uri(),
            scope_mode: default_scope_mode(),
            custom_scopes: Vec::new(),
            login_hint: String::new(),
        }
    }
}
