use crate::models::{DriveRecord, GoogleAccount};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
pub(in crate::api) struct AccountDriveRoleUpdateItem {
    pub drive_id: String,
    pub drive_name: String,
    pub ok: bool,
    pub action: String,
    pub effective_role: String,
    pub note: String,
    pub error: String,
}

pub(in crate::api) struct AccountDriveRoleUpdateOutcome {
    pub target_account_id: String,
    pub target_email: String,
    pub role: String,
    pub results: Vec<AccountDriveRoleUpdateItem>,
}

pub(super) struct RoleUpdateContext {
    pub(super) norm_role: &'static str,
    pub(super) target_acc: GoogleAccount,
    pub(super) target_email: String,
    pub(super) admin_acc: GoogleAccount,
    pub(super) drive_map: HashMap<String, DriveRecord>,
}

pub(super) fn role_update_error_item(
    drive_id: String,
    drive_name: String,
    error: String,
) -> AccountDriveRoleUpdateItem {
    AccountDriveRoleUpdateItem {
        drive_id,
        drive_name,
        ok: false,
        action: "error".into(),
        effective_role: String::new(),
        note: String::new(),
        error,
    }
}
