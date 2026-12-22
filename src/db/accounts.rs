use super::{BlockingReadDb, BlockingWriteDb, Database};
use crate::models::*;
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::Ordering;

impl BlockingReadDb {
    pub fn list_accounts(&self) -> Result<Vec<GoogleAccount>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare("SELECT id, json FROM gd_accounts ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(acc) =
                super::deserialize_json_row::<GoogleAccount>("gd_accounts", &id, &raw)
            {
                out.push(acc);
            }
        }
        Ok(out)
    }

    pub fn get_account(&self, id: &str) -> Result<Option<GoogleAccount>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .get_account_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM gd_accounts WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| super::deserialize_json_row("gd_accounts", id, &s)))
    }

    /// Batch-loads accounts matching `ids` in O(1) SQLite queries (chunked only above 500 IDs
    /// to respect SQLite's bind-parameter limit).
    pub fn get_accounts_by_ids(&self, ids: &[String]) -> Result<HashMap<String, GoogleAccount>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique_ids: Vec<&str> = Vec::with_capacity(ids.len());
        let mut seen: HashSet<&str> = HashSet::with_capacity(ids.len());
        for id in ids {
            if seen.insert(id.as_str()) {
                unique_ids.push(id.as_str());
            }
        }
        let conn = self.read_conn()?;
        let mut out = HashMap::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(500) {
            #[cfg(test)]
            self.inner
                .query_stats
                .get_accounts_by_ids_calls
                .fetch_add(1, Ordering::Relaxed);
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT id, json FROM gd_accounts WHERE id IN ({})",
                placeholders
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, raw) = row?;
                if let Some(acc) =
                    super::deserialize_json_row::<GoogleAccount>("gd_accounts", &id, &raw)
                {
                    out.insert(id, acc);
                }
            }
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn upsert_account(&self, acc: &GoogleAccount) -> Result<()> {
        let s = serde_json::to_string(acc)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_accounts (id, json) VALUES (?1, ?2)",
            params![acc.id, s],
        )?;
        Ok(())
    }

    pub fn delete_account(&self, id: &str) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM gd_accounts WHERE id = ?1", params![id])?;
        tx.execute(
            "DELETE FROM gd_account_drive_roles WHERE account_id = ?1",
            params![id],
        )?;
        tx.execute(
            "UPDATE gd_drives SET watch_account_id = '' WHERE watch_account_id = ?1",
            params![id],
        )?;
        // Remove deleted account from any pool referencing it
        let rows: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT id, json FROM gd_account_pools")?;
            let collected = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .filter_map(|r| r.ok())
                .collect();
            collected
        };
        for (pid, raw) in rows {
            if let Some(mut pool) =
                super::deserialize_json_row::<AccountPool>("gd_account_pools", &pid, &raw)
            {
                let before = pool.account_ids.len();
                pool.account_ids.retain(|a| a != id);
                if pool.account_ids.len() != before {
                    let s = serde_json::to_string(&pool)?;
                    tx.execute(
                        "UPDATE gd_account_pools SET json = ?2 WHERE id = ?1",
                        params![pid, s],
                    )?;
                }
            }
        }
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
                    super::deserialize_json_row::<GoogleAccount>("gd_accounts", &id, &raw)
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
                super::deserialize_json_row::<AccountPool>("gd_account_pools", pool_id, &s)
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
            super::deserialize_json_row::<AccountPool>("gd_account_pools", pool_id, &s)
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

    pub fn cleanup_delete_accounts_tx(
        &self,
        targets: &HashSet<String>,
        allow_bound: bool,
        prune_dangling: bool,
        target_pool_id: &str,
    ) -> Result<(Vec<String>, usize, Vec<serde_json::Value>)> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let mut primary_drive_names: HashMap<String, Vec<String>> = HashMap::new();
        {
            let mut stmt =
                tx.prepare("SELECT account_id, drive_name FROM gd_drives ORDER BY rowid ASC")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for r in rows {
                let (account_id, drive_name) = r?;
                if !account_id.trim().is_empty() {
                    primary_drive_names
                        .entry(account_id)
                        .or_default()
                        .push(drive_name);
                }
            }
        }

        // Load raw account IDs directly so unparsed rows in gd_accounts are never
        // mistakenly treated as dangling and stripped from gd_account_pools.
        let existing_account_ids: HashSet<String> = {
            let mut stmt = tx.prepare("SELECT id FROM gd_accounts")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut out = HashSet::new();
            for r in rows {
                out.insert(r?);
            }
            out
        };

        let mut deleted_acc: Vec<String> = Vec::new();
        let mut skipped: Vec<serde_json::Value> = Vec::new();

        {
            let mut del_acc_stmt = tx.prepare("DELETE FROM gd_accounts WHERE id = ?1")?;
            let mut del_roles_stmt =
                tx.prepare("DELETE FROM gd_account_drive_roles WHERE account_id = ?1")?;
            let mut clear_watch_stmt = tx.prepare(
                "UPDATE gd_drives SET watch_account_id = '' WHERE watch_account_id = ?1",
            )?;

            for aid in targets {
                if !allow_bound {
                    if let Some(dnames) = primary_drive_names.get(aid) {
                        let name = tx
                            .query_row(
                                "SELECT json FROM gd_accounts WHERE id = ?1",
                                params![aid],
                                |r| r.get::<_, String>(0),
                            )
                            .optional()?
                            .and_then(|raw| {
                                super::deserialize_json_row::<GoogleAccount>(
                                    "gd_accounts",
                                    aid,
                                    &raw,
                                )
                                .map(|acc| acc.name)
                            })
                            .unwrap_or_else(|| aid.clone());
                        skipped.push(serde_json::json!({
                            "account_id": aid,
                            "name": name,
                            "drives": dnames,
                        }));
                        continue;
                    }
                }
                if existing_account_ids.contains(aid) {
                    del_acc_stmt.execute(params![aid])?;
                    del_roles_stmt.execute(params![aid])?;
                    clear_watch_stmt.execute(params![aid])?;
                    deleted_acc.push(aid.clone());
                }
            }
        }

        let mut pruned = 0usize;
        if !deleted_acc.is_empty() || prune_dangling {
            let deleted_set: HashSet<&str> = deleted_acc.iter().map(|s| s.as_str()).collect();
            let remaining_existing_ids: HashSet<&str> = existing_account_ids
                .iter()
                .map(|s| s.as_str())
                .filter(|id| !deleted_set.contains(*id))
                .collect();

            let pool_rows: Vec<(String, String)> = {
                let mut stmt =
                    tx.prepare("SELECT id, json FROM gd_account_pools ORDER BY rowid ASC")?;
                let collected = stmt
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    .filter_map(|r| r.ok())
                    .collect();
                collected
            };

            let mut update_pool_stmt =
                tx.prepare("UPDATE gd_account_pools SET json = ?2 WHERE id = ?1")?;
            for (pid, raw) in pool_rows {
                if let Some(mut pool) =
                    super::deserialize_json_row::<AccountPool>("gd_account_pools", &pid, &raw)
                {
                    let mut changed = false;
                    if !deleted_set.is_empty() {
                        let before_del = pool.account_ids.len();
                        pool.account_ids
                            .retain(|id| !deleted_set.contains(id.as_str()));
                        if pool.account_ids.len() != before_del {
                            changed = true;
                        }
                    }
                    if prune_dangling && (target_pool_id.is_empty() || pool.id == target_pool_id) {
                        let before_prune = pool.account_ids.len();
                        pool.account_ids
                            .retain(|id| remaining_existing_ids.contains(id.as_str()));
                        let diff = before_prune - pool.account_ids.len();
                        if diff > 0 {
                            pruned += diff;
                            changed = true;
                        }
                    }
                    if changed {
                        let s = serde_json::to_string(&pool)?;
                        update_pool_stmt.execute(params![pid, s])?;
                    }
                }
            }
        }

        tx.commit()?;
        Ok((deleted_acc, pruned, skipped))
    }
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

impl BlockingReadDb {
    pub fn list_pools(&self) -> Result<Vec<AccountPool>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare("SELECT id, json FROM gd_account_pools ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(p) =
                super::deserialize_json_row::<AccountPool>("gd_account_pools", &id, &raw)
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
        Ok(raw.and_then(|s| super::deserialize_json_row("gd_account_pools", id, &s)))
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

    pub fn upsert_account_drive_role(&self, r: &AccountDriveRole) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_account_drive_roles (
                account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                r.account_id,
                r.drive_id,
                r.role,
                if r.can_read { 1 } else { 0 },
                if r.can_upload { 1 } else { 0 },
                if r.can_trash_move { 1 } else { 0 },
                r.error,
                r.checked_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn upsert_account_drive_roles_batch(&self, roles: &[AccountDriveRole]) -> Result<()> {
        if roles.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO gd_account_drive_roles (
                    account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for r in roles {
                stmt.execute(params![
                    r.account_id,
                    r.drive_id,
                    r.role,
                    if r.can_read { 1 } else { 0 },
                    if r.can_upload { 1 } else { 0 },
                    if r.can_trash_move { 1 } else { 0 },
                    r.error,
                    r.checked_at.to_rfc3339(),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_account_drive_roles(&self) -> Result<Vec<AccountDriveRole>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
             FROM gd_account_drive_roles ORDER BY drive_id ASC, account_id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let checked_s: String = r.get(7)?;
            Ok(AccountDriveRole {
                account_id: r.get(0)?,
                drive_id: r.get(1)?,
                role: r.get(2)?,
                can_read: r.get::<_, i64>(3)? != 0,
                can_upload: r.get::<_, i64>(4)? != 0,
                can_trash_move: r.get::<_, i64>(5)? != 0,
                error: r.get(6)?,
                checked_at: DateTime::parse_from_rfc3339(&checked_s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_account_drive_roles_for_drive(
        &self,
        drive_id: &str,
    ) -> Result<HashMap<String, AccountDriveRole>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT account_id, drive_id, role, can_read, can_upload, can_trash_move, error, checked_at
             FROM gd_account_drive_roles WHERE drive_id = ?1",
        )?;
        let rows = stmt.query_map(params![drive_id], |r| {
            let checked_s: String = r.get(7)?;
            Ok(AccountDriveRole {
                account_id: r.get(0)?,
                drive_id: r.get(1)?,
                role: r.get(2)?,
                can_read: r.get::<_, i64>(3)? != 0,
                can_upload: r.get::<_, i64>(4)? != 0,
                can_trash_move: r.get::<_, i64>(5)? != 0,
                error: r.get(6)?,
                checked_at: DateTime::parse_from_rfc3339(&checked_s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let item = row?;
            out.insert(item.account_id.clone(), item);
        }
        Ok(out)
    }
}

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

    pub async fn delete_account(&self, id: &str) -> Result<()> {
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
    ) -> Result<(Vec<String>, usize, Vec<serde_json::Value>)> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::*;
    use chrono::Utc;
    use std::sync::Arc;
    use tempfile::TempDir;

    #[test]
    fn test_get_accounts_by_ids_batches_in_single_query() {
        let tmp = TempDir::new().unwrap();
        let db_handle = Database::open(&tmp.path().join("batch_accts.db")).unwrap();
        let db = db_handle.blocking();

        for i in 0..25 {
            let acc = GoogleAccount {
                id: format!("acc_{:02}", i),
                name: format!("Acc {}", i),
                email: format!("acc{}@example.com", i),
                auth_type: GoogleAuthType::ServiceAccount,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: String::new(),
                sa_project_id: format!("proj_{}", i % 3),
                sa_token_uri: String::new(),
                oauth_scopes: String::new(),
                qps_limit: None,
                enabled: i % 5 != 0,
                read_only_lock: true,
                created_at: Utc::now(),
            };
            db.upsert_account(&acc).unwrap();
        }

        db_handle.reset_query_stats();
        assert!(db.get_accounts_by_ids(&[]).unwrap().is_empty());
        assert_eq!(db_handle.query_stats().get_accounts_by_ids_calls, 0);

        let mut req_ids: Vec<String> = (0..20).map(|i| format!("acc_{:02}", i)).collect();
        req_ids.push("acc_03".to_string()); // duplicate
        req_ids.push("acc_missing".to_string()); // non-existent

        let loaded = db.get_accounts_by_ids(&req_ids).unwrap();
        assert_eq!(loaded.len(), 20);
        assert!(loaded.contains_key("acc_00"));
        assert!(loaded.contains_key("acc_19"));
        assert!(!loaded.contains_key("acc_missing"));

        let qstats = db_handle.query_stats();
        assert_eq!(
            qstats.get_accounts_by_ids_calls, 1,
            "Batch account lookup must execute in a single SQLite query"
        );
        assert_eq!(qstats.get_account_calls, 0);
    }

    #[test]
    fn test_transactional_writes_save_pending_approval_delete_account_delete_pool() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("tx_writes.db"))
            .unwrap()
            .blocking();

        // 1. save_pending_approval deduplicates and commits atomically under concurrency.
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let mut handles = Vec::new();
        for i in 0..4 {
            let db_c = db.clone();
            let bar = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let batch = PendingApprovalBatch {
                    id: format!("batch_{}", i),
                    kind: ApprovalBatchKind::DeleteCircuitBreaker,
                    task_id: "task_tx".into(),
                    task_name: "TxTask".into(),
                    created_at: Utc::now(),
                    reason: "tx test".into(),
                    breaker_meta: None,
                    delete_strm_paths: vec!["/a/b.strm".into(), "/a/a.strm".into()],
                    delete_folder_paths: vec![],
                    delete_meta_paths: vec![],
                    oversized_meta_items: Vec::new(),
                };
                bar.wait();
                db_c.save_pending_approval(&batch).unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let pending = db.list_pending_approvals().unwrap();
        assert_eq!(
            pending.len(),
            1,
            "deduplicated save_pending_approval must leave exactly 1 batch"
        );

        // 2. delete_account atomically removes account, drive roles, watch_account_id, and pool membership.
        let acc = GoogleAccount {
            id: "acc_tx_1".into(),
            name: "Acc1".into(),
            email: "sa@example.com".into(),
            auth_type: GoogleAuthType::ServiceAccount,
            client_id: String::new(),
            client_secret: String::new(),
            refresh_token: String::new(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            oauth_scopes: String::new(),
            created_at: Utc::now(),
        };
        db.upsert_account(&acc).unwrap();
        db.upsert_account_drive_role(&AccountDriveRole {
            account_id: "acc_tx_1".into(),
            drive_id: "drv_tx".into(),
            role: "organizer".into(),
            can_read: true,
            can_upload: true,
            can_trash_move: true,
            error: String::new(),
            checked_at: Utc::now(),
        })
        .unwrap();
        let pool = AccountPool {
            id: "pool_tx_1".into(),
            name: "Pool1".into(),
            description: String::new(),
            account_ids: vec!["acc_tx_1".into(), "acc_other".into()],
            strategy: PoolScheduleStrategy::RoundRobin,
            max_concurrency: 4,
            cooldown_base_secs: 60,
            created_at: Utc::now(),
        };
        db.upsert_pool(&pool).unwrap();
        let mut drv = sample_drive("drv_tx", "TxDrive");
        drv.watch_account_id = "acc_tx_1".into();
        drv.pool_id = "pool_tx_1".into();
        db.upsert_drive(&drv).unwrap();

        db.delete_account("acc_tx_1").unwrap();
        assert!(db.get_account("acc_tx_1").unwrap().is_none());
        assert!(db.list_account_drive_roles().unwrap().is_empty());
        assert_eq!(
            db.get_drive("drv_tx").unwrap().unwrap().watch_account_id,
            ""
        );
        assert_eq!(
            db.get_pool("pool_tx_1").unwrap().unwrap().account_ids,
            vec!["acc_other".to_string()]
        );

        // 3. delete_pool atomically removes pool and clears drive pool_id.
        db.delete_pool("pool_tx_1").unwrap();
        assert!(db.get_pool("pool_tx_1").unwrap().is_none());
        assert_eq!(db.get_drive("drv_tx").unwrap().unwrap().pool_id, "");
    }

    #[test]
    fn test_upsert_account_drive_roles_batch_inserts_replaces_and_rolls_back() {
        let tmp = TempDir::new().unwrap();
        let db_handle = Database::open(&tmp.path().join("batch_roles.db")).unwrap();
        let db = db_handle.blocking();

        db.upsert_account_drive_roles_batch(&[]).unwrap();
        assert!(db.list_account_drive_roles().unwrap().is_empty());

        let now = Utc::now();
        let make_role =
            |acc_id: &str, drive_id: &str, role: &str, can_write: bool| AccountDriveRole {
                account_id: acc_id.into(),
                drive_id: drive_id.into(),
                role: role.into(),
                can_read: true,
                can_upload: can_write,
                can_trash_move: can_write,
                error: String::new(),
                checked_at: now,
            };

        let initial = vec![
            make_role("acc_1", "drv_1", "viewer", false),
            make_role("acc_2", "drv_1", "content_manager", true),
            make_role("acc_1", "drv_2", "manager", true),
        ];
        db.upsert_account_drive_roles_batch(&initial).unwrap();
        let loaded = db.list_account_drive_roles_for_drive("drv_1").unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded["acc_1"].role, "viewer");
        assert!(!loaded["acc_1"].can_upload);
        assert_eq!(loaded["acc_2"].role, "content_manager");
        assert!(loaded["acc_2"].can_trash_move);

        let updates = vec![
            make_role("acc_1", "drv_1", "manager", true),
            make_role("acc_3", "drv_1", "contributor", true),
        ];
        db.upsert_account_drive_roles_batch(&updates).unwrap();
        let loaded_after = db.list_account_drive_roles_for_drive("drv_1").unwrap();
        assert_eq!(loaded_after.len(), 3);
        assert_eq!(loaded_after["acc_1"].role, "manager");
        assert!(loaded_after["acc_1"].can_upload);
        assert_eq!(loaded_after["acc_2"].role, "content_manager");
        assert_eq!(loaded_after["acc_3"].role, "contributor");
        assert_eq!(db.list_account_drive_roles().unwrap().len(), 4);

        {
            let conn = db_handle.lock_writer_raw();
            conn.execute_batch(
                "CREATE TRIGGER fail_role_bad BEFORE INSERT ON gd_account_drive_roles
                 WHEN NEW.account_id = 'acc_bad'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected_role_fail');
                 END;",
            )
            .unwrap();
        }
        let failing = vec![
            make_role("acc_4", "drv_1", "viewer", false),
            make_role("acc_bad", "drv_1", "viewer", false),
        ];
        let err = db
            .upsert_account_drive_roles_batch(&failing)
            .expect_err("trigger failure must roll back entire role batch");
        assert!(err.to_string().contains("injected_role_fail"));

        let after_rollback = db.list_account_drive_roles_for_drive("drv_1").unwrap();
        assert!(!after_rollback.contains_key("acc_4"));
        assert!(!after_rollback.contains_key("acc_bad"));
    }
}
