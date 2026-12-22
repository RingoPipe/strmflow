use super::ServiceAccountImportItem;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::{AccountPool, GoogleAccount, GoogleAuthType, PoolScheduleStrategy};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use std::collections::HashSet;
#[cfg(test)]
use std::sync::atomic::Ordering;

impl BlockingReadDb {
    pub fn list_pools(&self) -> Result<Vec<AccountPool>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare("SELECT id, json FROM gd_account_pools ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(p) =
                crate::db::deserialize_json_row::<AccountPool>("gd_account_pools", &id, &raw)
            {
                out.push(p);
            }
        }
        Ok(out)
    }

    pub fn get_pool(&self, id: &str) -> Result<Option<AccountPool>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .get_pool_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM gd_account_pools WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| crate::db::deserialize_json_row("gd_account_pools", id, &s)))
    }
}

impl BlockingWriteDb {
    pub fn upsert_pool(&self, pool: &AccountPool) -> Result<()> {
        let s = serde_json::to_string(pool)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
            params![pool.id, s],
        )?;
        Ok(())
    }

    pub fn delete_pool(&self, id: &str) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM gd_account_pools WHERE id = ?1", params![id])?;
        tx.execute(
            "UPDATE gd_drives SET pool_id = '' WHERE pool_id = ?1",
            params![id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn import_service_accounts_tx(
        &self,
        items: &[ServiceAccountImportItem],
        pool_id: &str,
        new_pool_name: &str,
    ) -> Result<(usize, usize, Vec<String>, Option<String>)> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let existing_accounts: Vec<GoogleAccount> = {
            let mut stmt = tx.prepare("SELECT id, json FROM gd_accounts ORDER BY rowid ASC")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let mut out = Vec::new();
            for r in rows {
                let (id, raw) = r?;
                if let Some(a) =
                    crate::db::deserialize_json_row::<GoogleAccount>("gd_accounts", &id, &raw)
                {
                    out.push(a);
                }
            }
            out
        };

        let mut added_ids = Vec::with_capacity(items.len());
        let mut updated_count = 0usize;
        let mut created_count = 0usize;

        {
            let mut upsert_stmt =
                tx.prepare("INSERT OR REPLACE INTO gd_accounts (id, json) VALUES (?1, ?2)")?;
            for item in items {
                let existing = existing_accounts
                    .iter()
                    .find(|a| a.is_service_account() && a.email.eq_ignore_ascii_case(&item.email));

                let acc = GoogleAccount {
                    id: existing
                        .map(|e| e.id.clone())
                        .unwrap_or_else(|| format!("sa-{}", uuid::Uuid::new_v4().simple())),
                    name: existing
                        .map(|e| e.name.clone())
                        .unwrap_or_else(|| item.default_label.clone()),
                    email: item.email.clone(),
                    auth_type: GoogleAuthType::ServiceAccount,
                    client_id: item.client_id.clone(),
                    client_secret: String::new(),
                    refresh_token: String::new(),
                    sa_private_key: item.sa_private_key.clone(),
                    sa_project_id: item.sa_project_id.clone(),
                    sa_token_uri: item.sa_token_uri.clone(),
                    oauth_scopes: String::new(),
                    qps_limit: item.qps_limit,
                    enabled: true,
                    read_only_lock: item.read_only_lock,
                    created_at: existing.map(|e| e.created_at).unwrap_or_else(Utc::now),
                };

                let s = serde_json::to_string(&acc)?;
                upsert_stmt.execute(params![acc.id, s])?;

                added_ids.push(acc.id);
                if existing.is_some() {
                    updated_count += 1;
                } else {
                    created_count += 1;
                }
            }
        }

        let mut attached_pool_id: Option<String> = None;
        if !pool_id.is_empty() {
            let raw_pool: Option<String> = tx
                .query_row(
                    "SELECT json FROM gd_account_pools WHERE id = ?1",
                    params![pool_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(mut pool) = raw_pool.and_then(|s| {
                crate::db::deserialize_json_row::<AccountPool>("gd_account_pools", pool_id, &s)
            }) {
                for aid in &added_ids {
                    if !pool.account_ids.contains(aid) {
                        pool.account_ids.push(aid.clone());
                    }
                }
                let s = serde_json::to_string(&pool)?;
                tx.execute(
                    "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
                    params![pool.id, s],
                )?;
                attached_pool_id = Some(pool.id);
            }
        } else if !new_pool_name.is_empty() && !added_ids.is_empty() {
            let pool = AccountPool {
                id: format!("pool-{}", uuid::Uuid::new_v4().simple()),
                name: new_pool_name.to_string(),
                description: format!("由 {} 个 Service Account 自动创建", added_ids.len()),
                account_ids: added_ids.clone(),
                strategy: PoolScheduleStrategy::LeastInflight,
                max_concurrency: 0,
                cooldown_base_secs: 15,
                created_at: Utc::now(),
            };
            let s = serde_json::to_string(&pool)?;
            tx.execute(
                "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
                params![pool.id, s],
            )?;
            attached_pool_id = Some(pool.id);
        }

        tx.commit()?;
        Ok((created_count, updated_count, added_ids, attached_pool_id))
    }

    pub fn cleanup_remove_from_pool_tx(
        &self,
        pool_id: &str,
        targets: &HashSet<String>,
        prune_dangling: bool,
    ) -> Result<Option<(usize, usize)>> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let raw_pool: Option<String> = tx
            .query_row(
                "SELECT json FROM gd_account_pools WHERE id = ?1",
                params![pool_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(mut pool) = raw_pool.and_then(|s| {
            crate::db::deserialize_json_row::<AccountPool>("gd_account_pools", pool_id, &s)
        }) else {
            return Ok(None);
        };

        let existing_ids: HashSet<String> = {
            let mut stmt = tx.prepare("SELECT id FROM gd_accounts")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut out = HashSet::new();
            for r in rows {
                out.insert(r?);
            }
            out
        };

        let mut removed = 0usize;
        let mut pruned = 0usize;
        let mut next_ids = Vec::with_capacity(pool.account_ids.len());
        for aid in &pool.account_ids {
            if targets.contains(aid) {
                removed += 1;
            } else if prune_dangling && !existing_ids.contains(aid) {
                pruned += 1;
            } else {
                next_ids.push(aid.clone());
            }
        }
        pool.account_ids = next_ids;
        let s = serde_json::to_string(&pool)?;
        tx.execute(
            "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
            params![pool.id, s],
        )?;
        tx.commit()?;
        Ok(Some((removed, pruned)))
    }
}
