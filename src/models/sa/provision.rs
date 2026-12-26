use serde::{Deserialize, Serialize};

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
    #[serde(default = "crate::models::default_true")]
    pub read_only_lock: bool,
    #[serde(default)]
    pub qps_limit: Option<f64>,
    #[serde(default)]
    pub pool_id: String,
    #[serde(default)]
    pub new_pool_name: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    /// `"generate_only"` | `"org_group"` | `"free_group"` | `"direct_sa"`
    #[serde(default)]
    pub auth_mode: String,
    /// For `"org_group"`: OAuth account of Cloud Identity / Workspace domain admin.
    #[serde(default)]
    pub org_group_account_id: String,
    /// For `"org_group"` or `"free_group"`: target group email (e.g. `sa-pool@example.com` or `xxx@googlegroups.com`).
    #[serde(default)]
    pub group_email: String,
    #[serde(default)]
    pub group_name: String,
    #[serde(default = "crate::models::default_true")]
    pub create_group_if_missing: bool,
    /// For `"org_group"`, `"free_group"` (when `grant_group_to_drives=true`), or `"direct_sa"`: Shared Drive Manager OAuth account.
    #[serde(default)]
    pub drive_admin_account_id: String,
    #[serde(default)]
    pub drive_ids: Vec<String>,
    /// `"reader"` | `"fileOrganizer"` | `"contributor"`
    #[serde(default)]
    pub drive_role: String,
    /// For `"free_group"`: whether to also call Drive API to add `group_email` onto `drive_ids`.
    #[serde(default = "crate::models::default_true")]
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
