use serde::{Deserialize, Serialize};

// ============================================================================
// Auto SA Provisioning & Shared Drive Permission Management DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcpProjectBrief {
    pub project_id: String,
    pub name: String,
    pub lifecycle_state: String,
    #[serde(default)]
    pub existing_sa_count: Option<usize>,
    #[serde(default)]
    pub drive_api_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrivePermissionBrief {
    pub id: String,
    pub perm_type: String, // "user" | "group" | "domain" | "anyone"
    pub role: String,      // "organizer" | "fileOrganizer" | "writer" | "commenter" | "reader"
    pub email_address: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveAdminCheckItem {
    pub drive_id: String,
    pub drive_name: String,
    pub can_manage_members: bool,
    pub domain_users_only: bool,
    pub total_members: usize,
    pub group_members: usize,
    pub direct_sa_members: usize,
    pub remaining_slots: usize,
    pub already_present_count: usize,
    pub error: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaProvisionRunReq {
    /// Whether to generate new SAs via `gcp_account_id`; if false, uses existing `pool_id` / `account_ids`.
    #[serde(default)]
    pub generate_sas: bool,
    #[serde(default)]
    pub gcp_account_id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub create_new_project: bool,
    #[serde(default)]
    pub new_project_name: String,
    #[serde(default)]
    pub sa_count: usize,
    #[serde(default)]
    pub sa_name_prefix: String,
    #[serde(default = "super::default_true")]
    pub read_only_lock: bool,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub new_pool_name: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    /// "generate_only" | "org_group" | "free_group" | "direct_sa"
    #[serde(default)]
    pub auth_mode: String,
    /// For "org_group": OAuth account of Cloud Identity / Workspace domain admin.
    #[serde(default)]
    pub org_group_account_id: String,
    /// For "org_group" or "free_group": target group email (e.g. sa-pool@example.com or xxx@googlegroups.com).
    #[serde(default)]
    pub group_email: String,
    #[serde(default)]
    pub group_name: String,
    #[serde(default = "super::default_true")]
    pub create_group_if_missing: bool,
    /// For "org_group", "free_group" (when `grant_group_to_drives=true`), or "direct_sa": Shared Drive Manager OAuth account.
    #[serde(default)]
    pub drive_admin_account_id: String,
    #[serde(default)]
    pub drive_ids: Vec<String>,
    /// "reader" | "fileOrganizer" | "contributor"
    #[serde(default)]
    pub drive_role: String,
    /// For "free_group": whether to also call Drive API to add `group_email` onto `drive_ids`.
    #[serde(default = "super::default_true")]
    pub grant_group_to_drives: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaProvisionStepLog {
    pub stage: String,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaProvisionRunReport {
    pub project_id: String,
    pub pool_id: String,
    pub auth_mode: String,
    pub created_sa_count: usize,
    pub created_sa_emails: Vec<String>,
    pub target_sa_emails: Vec<String>,
    pub group_email: String,
    pub group_members_added: usize,
    pub group_members_skipped: usize,
    pub drive_perms_created: usize,
    pub drive_perms_updated: usize,
    pub drive_perms_skipped: usize,
    pub cancelled: bool,
    pub duration_ms: u128,
    pub steps: Vec<SaProvisionStepLog>,
    pub errors: Vec<String>,
}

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
    #[serde(default = "super::default_true")]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgGroupBrief {
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub direct_members_count: Option<usize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaCleanupReq {
    #[serde(default = "super::default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    // Stage 1: Shared Drive Permission Revoke
    #[serde(default)]
    pub revoke_drive_permissions: bool,
    #[serde(default)]
    pub drive_admin_account_id: String,
    #[serde(default)]
    pub drive_ids: Vec<String>,
    #[serde(default)]
    pub group_email: String,
    // Stage 2: Org Group Cleanup (Mode 1)
    #[serde(default)]
    pub remove_from_org_group: bool,
    #[serde(default)]
    pub delete_org_group: bool,
    #[serde(default)]
    pub org_group_account_id: String,
    // Stage 3: Cloud GCP SA Deletion (keeps GCP project intact)
    #[serde(default)]
    pub delete_gcp_sas: bool,
    #[serde(default)]
    pub gcp_account_id: String,
    // Stage 4: Local StrmFlow Record Cleanup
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
    // Stage 1
    pub drive_matched: usize,
    pub drive_revoked: usize,
    pub drive_items: Vec<SaRevokeItem>,
    // Stage 2
    pub is_free_google_group: bool,
    pub free_group_manage_url: String,
    pub org_group_email: String,
    pub org_group_members_matched: usize,
    pub org_group_members_removed: usize,
    pub org_group_members: Vec<OrgGroupCleanupMemberItem>,
    pub org_group_will_delete: bool,
    pub org_group_deleted: bool,
    // Stage 3
    pub gcp_sas_matched: usize,
    pub gcp_sas_deleted: usize,
    pub gcp_sas: Vec<GcpSaCleanupItem>,
    // Stage 4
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
