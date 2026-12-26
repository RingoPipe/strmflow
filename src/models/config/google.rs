use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
