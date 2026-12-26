use super::init::normalize_loaded_config_secrets;
#[cfg(test)]
use crate::db::Database;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::models::AppConfig;
use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension};

impl BlockingReadDb {
    pub fn get_kv(&self, key: &str) -> Result<Option<String>> {
        let conn = self.read_conn()?;
        conn.query_row("SELECT val FROM app_kv WHERE key = ?1", params![key], |r| {
            r.get(0)
        })
        .optional()
        .map_err(Into::into)
    }
}

impl BlockingWriteDb {
    pub fn set_kv(&self, key: &str, val: &str) -> Result<()> {
        let (parsed_config, persisted_val) = if key == "config" {
            let mut cfg = serde_json::from_str::<AppConfig>(val)
                .context("Failed to deserialize AppConfig for key 'config'")?;
            let normalized_val = if normalize_loaded_config_secrets(&mut cfg) {
                Some(serde_json::to_string(&cfg)?)
            } else {
                None
            };
            (Some(cfg), normalized_val)
        } else {
            (None, None)
        };
        let value_to_store = persisted_val.as_deref().unwrap_or(val);
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES (?1, ?2)",
            params![key, value_to_store],
        )?;
        if let Some(cfg) = parsed_config {
            *self.inner.config_cache.write() = Ok(cfg);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn corrupt_kv_for_test(&self, key: &str, val: &str) -> Result<()> {
        self.corrupt_kv_row_without_cache_for_test(key, val)?;
        if key == "config" {
            let _ = self.reload_config();
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn corrupt_kv_row_without_cache_for_test(&self, key: &str, val: &str) -> Result<()> {
        let conn = self.inner.writer.lock();
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES (?1, ?2)",
            params![key, val],
        )?;
        Ok(())
    }
}

#[cfg(test)]
impl Database {
    pub(crate) fn corrupt_kv_for_test(&self, key: &str, val: &str) -> Result<()> {
        self.blocking().corrupt_kv_for_test(key, val)
    }

    pub(crate) fn corrupt_kv_row_without_cache_for_test(&self, key: &str, val: &str) -> Result<()> {
        self.blocking()
            .corrupt_kv_row_without_cache_for_test(key, val)
    }
}
