use crate::models::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Serialize)]
pub(in crate::api) struct AccountAuditItem {
    pub account_id: String,
    pub name: String,
    pub email: String,
    pub auth_type: GoogleAuthType,
    pub sa_project_id: String,
    pub enabled: bool,
    pub status: String,
    pub latency_ms: u64,
    pub reason: String,
    pub pool_names: Vec<String>,
    pub bound_drives: Vec<String>,
    pub is_drive_primary: bool,
}

pub(in crate::api) struct AccountAuditOutcome {
    pub pool_id: String,
    pub pool_name: String,
    pub total: usize,
    pub ok_count: usize,
    pub dead_count: usize,
    pub no_drive_count: usize,
    pub transient_count: usize,
    pub dangling_account_ids: Vec<String>,
    pub items: Vec<AccountAuditItem>,
}

pub(super) struct AuditLookupMaps {
    pub shared_drive_ids: HashSet<String>,
    pub pools_by_acc: HashMap<String, Vec<String>>,
    pub bound_by_acc: HashMap<String, (Vec<String>, bool)>,
    pub roles_by_acc: HashMap<String, Vec<AccountDriveRole>>,
}

pub(super) struct AuditPlan {
    pub pool_id: String,
    pub pool_name: String,
    pub targets: Vec<GoogleAccount>,
    pub dangling_account_ids: Vec<String>,
    pub maps: AuditLookupMaps,
}

pub(super) struct AuditAccountContext {
    pub pool_names: Vec<String>,
    pub bound_drives: Vec<String>,
    pub is_drive_primary: bool,
    pub acc_roles: Vec<AccountDriveRole>,
    pub has_shared_drives: bool,
}
