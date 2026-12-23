use super::provision::SaProvisionStepLog;
use super::revoke::SaRevokeItem;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub struct SaCleanupReq {
    #[serde(default = "crate::models::default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    // Shared Drive permission revoke
    #[serde(default)]
    pub revoke_drive_permissions: bool,
    #[serde(default)]
    pub drive_admin_account_id: String,
    #[serde(default)]
    pub drive_ids: Vec<String>,
    #[serde(default)]
    pub group_email: String,
    // Org group cleanup (Mode 1)
    #[serde(default)]
    pub remove_from_org_group: bool,
    #[serde(default)]
    pub delete_org_group: bool,
    #[serde(default)]
    pub org_group_account_id: String,
    // Cloud GCP SA deletion (keeps GCP project intact)
    #[serde(default)]
    pub delete_gcp_sas: bool,
    #[serde(default)]
    pub gcp_account_id: String,
    // Local StrmFlow record cleanup
    #[serde(default)]
    pub delete_local_sas: bool,
    #[serde(default)]
    pub delete_pool: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgGroupCleanupMemberItem {
    pub group_email: String,
    pub member_email: String,
    pub removed: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcpSaCleanupItem {
    pub project_id: String,
    pub sa_email: String,
    pub exists_in_gcp: bool,
    pub deleted: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSaCleanupItem {
    pub account_id: String,
    pub name: String,
    pub email: String,
    pub shared_with_other_pools: bool,
    pub used_as_drive_primary: bool,
    pub will_delete: bool,
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaCleanupReport {
    pub dry_run: bool,
    pub cancelled: bool,
    pub duration_ms: u128,
    pub total_matched: usize,
    pub total_executed: usize,
    pub drive_matched: usize,
    pub drive_revoked: usize,
    pub drive_items: Vec<SaRevokeItem>,
    pub is_free_google_group: bool,
    pub free_group_manage_url: String,
    pub org_group_email: String,
    pub org_group_members_matched: usize,
    pub org_group_members_removed: usize,
    pub org_group_members: Vec<OrgGroupCleanupMemberItem>,
    pub org_group_will_delete: bool,
    pub org_group_deleted: bool,
    pub gcp_sas_matched: usize,
    pub gcp_sas_deleted: usize,
    pub gcp_sas: Vec<GcpSaCleanupItem>,
    pub local_sas_matched: usize,
    pub local_sas_deleted: usize,
    pub local_sas: Vec<LocalSaCleanupItem>,
    pub pool_will_delete: bool,
    pub pool_deleted: bool,
    pub unbound_drives: Vec<String>,
    // Logs & Errors
    pub steps: Vec<SaProvisionStepLog>,
    pub errors: Vec<String>,
}
