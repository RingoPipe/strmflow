use crate::db::{BlockingReadDb, BlockingWriteDb, ClearedWatchChannel, ClearedWatchTarget};
use crate::models::{AccountPool, GoogleAccount};
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::Ordering;

pub(super) fn collect_cleared_watch_targets_for_accounts(
    tx: &Transaction<'_>,
    account_ids: &[String],
) -> Result<Vec<ClearedWatchTarget>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    let deleted_set: HashSet<&str> = account_ids.iter().map(String::as_str).collect();
    let drive_rows: Vec<(String, String, String, String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT drive_id, account_id, watch_account_id, watch_channel_id, watch_resource_id
             FROM gd_drives
             WHERE watch_channel_id != '' OR watch_resource_id != ''",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };

    let mut account_cache: HashMap<String, Option<GoogleAccount>> = HashMap::new();
    let mut cleared_watches = Vec::new();
    for (drive_id, account_id, watch_account_id, channel_id, resource_id) in drive_rows {
        if !deleted_set.contains(account_id.as_str())
            && !deleted_set.contains(watch_account_id.as_str())
        {
            continue;
        }
        let effective_account_id = if watch_account_id.trim().is_empty() {
            account_id
        } else {
            watch_account_id
        };
        let account = if effective_account_id.trim().is_empty() {
            None
        } else if let Some(cached) = account_cache.get(&effective_account_id) {
            cached.clone()
        } else {
            let loaded = tx
                .query_row(
                    "SELECT json FROM gd_accounts WHERE id = ?1",
                    params![&effective_account_id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .and_then(|raw| {
                    crate::db::deserialize_json_row::<GoogleAccount>(
                        "gd_accounts",
                        &effective_account_id,
                        &raw,
                    )
                });
            account_cache.insert(effective_account_id.clone(), loaded.clone());
            loaded
        };
        cleared_watches.push(ClearedWatchTarget {
            drive_id,
            watch: ClearedWatchChannel {
                account_id: effective_account_id,
                channel_id,
                resource_id,
            },
            account,
        });
    }
    Ok(cleared_watches)
}

impl BlockingReadDb {
    pub fn list_accounts(&self) -> Result<Vec<GoogleAccount>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare("SELECT id, json FROM gd_accounts ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(acc) =
                crate::db::deserialize_json_row::<GoogleAccount>("gd_accounts", &id, &raw)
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
        Ok(raw.and_then(|s| crate::db::deserialize_json_row("gd_accounts", id, &s)))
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
                    crate::db::deserialize_json_row::<GoogleAccount>("gd_accounts", &id, &raw)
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

    pub fn delete_account(&self, id: &str) -> Result<Vec<ClearedWatchTarget>> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let cleared_watches = collect_cleared_watch_targets_for_accounts(&tx, &[id.to_string()])?;
        tx.execute("DELETE FROM gd_accounts WHERE id = ?1", params![id])?;
        tx.execute(
            "DELETE FROM gd_account_drive_roles WHERE account_id = ?1",
            params![id],
        )?;
        tx.execute(
            "UPDATE gd_drives
             SET watch_channel_id = '', watch_resource_id = '', watch_expiration = NULL
             WHERE account_id = ?1 OR watch_account_id = ?1",
            params![id],
        )?;
        tx.execute(
            "UPDATE gd_drives SET account_id = '' WHERE account_id = ?1",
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
                crate::db::deserialize_json_row::<AccountPool>("gd_account_pools", &pid, &raw)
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
        Ok(cleared_watches)
    }
}
