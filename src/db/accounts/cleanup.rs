use super::crud::collect_cleared_watch_targets_for_accounts;
use super::CleanupDeleteAccountsOutcome;
use crate::db::BlockingWriteDb;
use crate::models::{AccountPool, GoogleAccount};
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use std::collections::{HashMap, HashSet};

fn load_primary_drive_names_on_tx(tx: &Transaction<'_>) -> Result<HashMap<String, Vec<String>>> {
    let mut primary_drive_names: HashMap<String, Vec<String>> = HashMap::new();
    let mut stmt = tx.prepare("SELECT account_id, drive_name FROM gd_drives ORDER BY rowid ASC")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for r in rows {
        let (account_id, drive_name) = r?;
        if !account_id.trim().is_empty() {
            primary_drive_names
                .entry(account_id)
                .or_default()
                .push(drive_name);
        }
    }
    Ok(primary_drive_names)
}

fn prune_pools_after_account_cleanup_on_tx(
    tx: &Transaction<'_>,
    deleted_acc: &[String],
    existing_account_ids: &HashSet<String>,
    prune_dangling: bool,
    target_pool_id: &str,
) -> Result<usize> {
    if deleted_acc.is_empty() && !prune_dangling {
        return Ok(0);
    }
    let deleted_set: HashSet<&str> = deleted_acc.iter().map(|s| s.as_str()).collect();
    let remaining_existing_ids: HashSet<&str> = existing_account_ids
        .iter()
        .map(|s| s.as_str())
        .filter(|id| !deleted_set.contains(*id))
        .collect();

    let pool_rows: Vec<(String, String)> = {
        let mut stmt = tx.prepare("SELECT id, json FROM gd_account_pools ORDER BY rowid ASC")?;
        let mapped =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        mapped.collect::<std::result::Result<Vec<_>, _>>()?
    };

    let mut pruned = 0usize;
    let mut update_pool_stmt = tx.prepare("UPDATE gd_account_pools SET json = ?2 WHERE id = ?1")?;
    for (pid, raw) in pool_rows {
        if let Some(mut pool) =
            crate::db::deserialize_json_row::<AccountPool>("gd_account_pools", &pid, &raw)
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
    Ok(pruned)
}

impl BlockingWriteDb {
    pub fn cleanup_delete_accounts_tx(
        &self,
        targets: &HashSet<String>,
        allow_bound: bool,
        prune_dangling: bool,
        target_pool_id: &str,
    ) -> Result<CleanupDeleteAccountsOutcome> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let primary_drive_names = load_primary_drive_names_on_tx(&tx)?;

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
        let mut sorted_targets: Vec<&String> = targets.iter().collect();
        sorted_targets.sort();

        for aid in sorted_targets {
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
                            crate::db::deserialize_json_row::<GoogleAccount>(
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
                deleted_acc.push(aid.clone());
            }
        }

        let cleared_watches = collect_cleared_watch_targets_for_accounts(&tx, &deleted_acc)?;

        {
            let mut del_acc_stmt = tx.prepare("DELETE FROM gd_accounts WHERE id = ?1")?;
            let mut del_roles_stmt =
                tx.prepare("DELETE FROM gd_account_drive_roles WHERE account_id = ?1")?;
            let mut clear_watch_cols_stmt = tx.prepare(
                "UPDATE gd_drives
                 SET watch_channel_id = '', watch_resource_id = '', watch_expiration = NULL
                 WHERE account_id = ?1 OR watch_account_id = ?1",
            )?;
            let mut clear_primary_stmt =
                tx.prepare("UPDATE gd_drives SET account_id = '' WHERE account_id = ?1")?;
            let mut clear_watch_acc_stmt = tx.prepare(
                "UPDATE gd_drives SET watch_account_id = '' WHERE watch_account_id = ?1",
            )?;

            for aid in &deleted_acc {
                del_acc_stmt.execute(params![aid])?;
                del_roles_stmt.execute(params![aid])?;
                clear_watch_cols_stmt.execute(params![aid])?;
                clear_primary_stmt.execute(params![aid])?;
                clear_watch_acc_stmt.execute(params![aid])?;
            }
        }

        let pruned = prune_pools_after_account_cleanup_on_tx(
            &tx,
            &deleted_acc,
            &existing_account_ids,
            prune_dangling,
            target_pool_id,
        )?;

        tx.commit()?;
        Ok(CleanupDeleteAccountsOutcome {
            deleted_accounts: deleted_acc,
            dangling_pruned: pruned,
            skipped_bound: skipped,
            cleared_watches,
        })
    }
}
