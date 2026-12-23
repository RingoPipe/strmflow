use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgGroupBrief {
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub direct_members_count: Option<usize>,
}
