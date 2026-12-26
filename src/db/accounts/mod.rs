#![warn(clippy::too_many_lines)]

mod async_api;
mod cleanup;
mod crud;
mod pools;
mod roles;

#[cfg(test)]
mod tests;

use super::ClearedWatchTarget;

#[derive(Debug, Clone)]
pub struct CleanupDeleteAccountsOutcome {
    pub deleted_accounts: Vec<String>,
    pub dangling_pruned: usize,
    pub skipped_bound: Vec<serde_json::Value>,
    pub cleared_watches: Vec<ClearedWatchTarget>,
}

#[derive(Clone)]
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

impl std::fmt::Debug for ServiceAccountImportItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceAccountImportItem")
            .field("email", &self.email)
            .field("default_label", &self.default_label)
            .field("client_id", &self.client_id)
            .field(
                "sa_private_key",
                &if self.sa_private_key.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("sa_project_id", &self.sa_project_id)
            .field("sa_token_uri", &self.sa_token_uri)
            .field("qps_limit", &self.qps_limit)
            .field("read_only_lock", &self.read_only_lock)
            .finish()
    }
}
