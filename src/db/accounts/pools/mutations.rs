use crate::db::BlockingWriteDb;
use crate::models::AccountPool;
use anyhow::Result;
use rusqlite::{params, Transaction};

pub(super) fn save_pool_in_tx(tx: &Transaction<'_>, pool: &AccountPool) -> Result<()> {
    let s = serde_json::to_string(pool)?;
    tx.execute(
        "INSERT OR REPLACE INTO gd_account_pools (id, json) VALUES (?1, ?2)",
        params![pool.id, s],
    )?;
    Ok(())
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
}
