#![warn(clippy::too_many_lines)]

mod async_api;
mod cleanup;
mod crud;
mod pools;
mod roles;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

use super::ClearedWatchTarget;

#[derive(Debug, Clone)]
pub struct CleanupDeleteAccountsOutcome {
    pub deleted_accounts: Vec<String>,
    pub dangling_pruned: usize,
    pub skipped_bound: Vec<serde_json::Value>,
    pub cleared_watches: Vec<ClearedWatchTarget>,
}

#[derive(Debug, Clone)]
pub struct ServiceAccountImportItem {
    pub email: String,
    pub default_label: String,
    pub client_id: String,
    pub sa_private_key: String,
    pub sa_project_id: String,
    pub sa_token_uri: String,
    pub qps_limit: Option<f64>,
    pub read_only_lock: bool,
}
