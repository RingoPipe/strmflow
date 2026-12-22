use super::CleanupDeleteAccountsOutcome;
use crate::db::{ClearedWatchTarget, Database};
use crate::models::{AccountDriveRole, AccountPool, GoogleAccount};
use anyhow::Result;
use std::collections::{HashMap, HashSet};

#[allow(dead_code)]
impl Database {
    pub async fn list_accounts(&self) -> Result<Vec<GoogleAccount>> {
        self.run_blocking(|db| db.list_accounts()).await
    }

    pub async fn get_account(&self, id: &str) -> Result<Option<GoogleAccount>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_account(&id)).await
    }

    pub async fn get_accounts_by_ids(
        &self,
        ids: &[String],
    ) -> Result<HashMap<String, GoogleAccount>> {
        let ids = ids.to_vec();
        self.run_blocking(move |db| db.get_accounts_by_ids(&ids))
            .await
    }

    pub async fn upsert_account(&self, acc: &GoogleAccount) -> Result<()> {
        let acc = acc.clone();
        self.run_blocking_write(move |db| db.upsert_account(&acc))
            .await
    }

    pub async fn delete_account(&self, id: &str) -> Result<Vec<ClearedWatchTarget>> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_account(&id))
            .await
    }

    pub async fn cleanup_delete_accounts_tx(
        &self,
        targets: &HashSet<String>,
        allow_bound: bool,
        prune_dangling: bool,
        target_pool_id: &str,
    ) -> Result<CleanupDeleteAccountsOutcome> {
        let targets = targets.clone();
        let target_pool_id = target_pool_id.to_string();
        self.run_blocking_write(move |db| {
            db.cleanup_delete_accounts_tx(&targets, allow_bound, prune_dangling, &target_pool_id)
        })
        .await
    }

    pub async fn list_pools(&self) -> Result<Vec<AccountPool>> {
        self.run_blocking(|db| db.list_pools()).await
    }

    pub async fn get_pool(&self, id: &str) -> Result<Option<AccountPool>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_pool(&id)).await
    }

    pub async fn upsert_pool(&self, pool: &AccountPool) -> Result<()> {
        let pool = pool.clone();
        self.run_blocking_write(move |db| db.upsert_pool(&pool))
            .await
    }

    pub async fn delete_pool(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_pool(&id)).await
    }

    pub async fn upsert_account_drive_role(&self, r: &AccountDriveRole) -> Result<()> {
        let r = r.clone();
        self.run_blocking_write(move |db| db.upsert_account_drive_role(&r))
            .await
    }

    pub async fn upsert_account_drive_roles_batch(&self, roles: &[AccountDriveRole]) -> Result<()> {
        if roles.is_empty() {
            return Ok(());
        }
        let roles = roles.to_vec();
        self.run_blocking_write(move |db| db.upsert_account_drive_roles_batch(&roles))
            .await
    }

    pub async fn list_account_drive_roles(&self) -> Result<Vec<AccountDriveRole>> {
        self.run_blocking(|db| db.list_account_drive_roles()).await
    }

    pub async fn list_account_drive_roles_for_drive(
        &self,
        drive_id: &str,
    ) -> Result<HashMap<String, AccountDriveRole>> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| db.list_account_drive_roles_for_drive(&drive_id))
            .await
    }
}
