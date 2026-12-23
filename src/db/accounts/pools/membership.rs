use super::mutations::save_pool_in_tx;
use super::queries::load_pool_in_tx;
use crate::db::BlockingWriteDb;
use anyhow::Result;
use rusqlite::{Transaction, TransactionBehavior};
use std::collections::HashSet;

fn load_existing_account_ids(tx: &Transaction<'_>) -> Result<HashSet<String>> {
    let mut stmt = tx.prepare("SELECT id FROM gd_accounts")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = HashSet::new();
    for r in rows {
        out.insert(r?);
    }
    Ok(out)
}

impl BlockingWriteDb {
    pub fn cleanup_remove_from_pool_tx(
        &self,
        pool_id: &str,
        targets: &HashSet<String>,
        prune_dangling: bool,
    ) -> Result<Option<(usize, usize)>> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let Some(mut pool) = load_pool_in_tx(&tx, pool_id)? else {
            return Ok(None);
        };

        let existing_ids = load_existing_account_ids(&tx)?;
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
        save_pool_in_tx(&tx, &pool)?;
        tx.commit()?;
        Ok(Some((removed, pruned)))
    }
}
