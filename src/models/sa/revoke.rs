use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub struct SaProvisionRevokeReq {
    pub drive_admin_account_id: String,
    pub drive_ids: Vec<String>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    /// Optional explicit group email to revoke instead of (or in addition to) pool SA emails.
    #[serde(default)]
    pub group_email: String,
    #[serde(default = "crate::models::default_true")]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaRevokeItem {
    pub drive_id: String,
    pub drive_name: String,
    pub permission_id: String,
    pub perm_type: String,
    pub email: String,
    pub role: String,
    pub revoked: bool,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaProvisionRevokeReport {
    pub dry_run: bool,
    pub matched: usize,
    pub revoked: usize,
    pub items: Vec<SaRevokeItem>,
    pub errors: Vec<String>,
}
