use crate::db::BlockingReadDb;
use crate::models::AccountPool;
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Transaction};
#[cfg(test)]
use std::sync::atomic::Ordering;

pub(super) fn load_pool_in_tx(tx: &Transaction<'_>, pool_id: &str) -> Result<Option<AccountPool>> {
    let raw_pool: Option<String> = tx
        .query_row(
            "SELECT json FROM gd_account_pools WHERE id = ?1",
            params![pool_id],
            |r| r.get(0),
        )
        .optional()?;
    raw_pool
        .map(|s| {
            crate::db::deserialize_json_row_strict::<AccountPool>("gd_account_pools", pool_id, &s)
        })
        .transpose()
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
