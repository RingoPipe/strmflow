use super::init::normalize_loaded_config_secrets;
use crate::db::{BlockingReadDb, BlockingWriteDb, Database};
use crate::models::AppConfig;
use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use std::path::Path;

impl Database {
    pub fn load_config(&self) -> Result<AppConfig> {
        match &*self.inner.config_cache.read() {
            Ok(cfg) => Ok(cfg.clone()),
            Err(err) => Err(anyhow::anyhow!("{}", err)),
        }
    }
}

impl BlockingReadDb {
    pub fn load_config(&self) -> Result<AppConfig> {
        match &*self.inner.config_cache.read() {
            Ok(cfg) => Ok(cfg.clone()),
            Err(err) => Err(anyhow::anyhow!("{}", err)),
        }
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.inner.data_dir.as_deref()
    }
}

impl BlockingWriteDb {
    pub fn reload_config(&self) -> Result<AppConfig> {
        let conn = self.lock_writer();
        let raw: Option<String> = match conn
            .query_row("SELECT val FROM app_kv WHERE key = 'config'", [], |r| {
                r.get(0)
            })
            .optional()
        {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("Failed to load config from database: {}", e);
                *self.inner.config_cache.write() = Err(msg.clone());
                return Err(anyhow::anyhow!(msg));
            }
        };
        let Some(s) = raw else {
            let msg = "Persisted config entry missing from app_kv".to_string();
            *self.inner.config_cache.write() = Err(msg.clone());
            return Err(anyhow::anyhow!(msg));
        };
        match serde_json::from_str::<AppConfig>(&s) {
            Ok(mut cfg) => {
                if normalize_loaded_config_secrets(&mut cfg) {
                    let normalized = match serde_json::to_string(&cfg) {
                        Ok(val) => val,
                        Err(e) => {
                            let msg = format!("Failed to serialize normalized AppConfig: {}", e);
                            *self.inner.config_cache.write() = Err(msg.clone());
                            return Err(anyhow::anyhow!(msg));
                        }
                    };
                    if let Err(e) = conn.execute(
                        "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
                        params![normalized],
                    ) {
                        let msg = format!("Failed to persist normalized AppConfig: {}", e);
                        *self.inner.config_cache.write() = Err(msg.clone());
                        return Err(anyhow::anyhow!(msg));
                    }
                }
                *self.inner.config_cache.write() = Ok(cfg.clone());
                Ok(cfg)
            }
            Err(e) => {
                let msg = format!("Failed to deserialize persisted AppConfig: {}", e);
                *self.inner.config_cache.write() = Err(msg.clone());
                Err(anyhow::anyhow!(msg))
            }
        }
    }

    pub fn save_config(&self, cfg: &AppConfig) -> Result<()> {
        let s = serde_json::to_string(cfg)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
            params![s],
        )?;
        *self.inner.config_cache.write() = Ok(cfg.clone());
        Ok(())
    }

    pub fn update_config_if_changed<T, F>(&self, mutate: F) -> Result<(AppConfig, T)>
    where
        F: FnOnce(&mut AppConfig) -> Result<(bool, T)>,
    {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let raw: Option<String> = tx
            .query_row("SELECT val FROM app_kv WHERE key = 'config'", [], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(s) = raw else {
            anyhow::bail!("Persisted config entry missing from app_kv");
        };
        let mut cfg = serde_json::from_str::<AppConfig>(&s)
            .context("Failed to deserialize persisted AppConfig from app_kv")?;
        let normalized = normalize_loaded_config_secrets(&mut cfg);
        let normalized_snapshot = normalized.then(|| cfg.clone());
        let (changed, out) = mutate(&mut cfg)?;
        if changed || normalized {
            let to_persist = if changed {
                &cfg
            } else {
                normalized_snapshot.as_ref().unwrap_or(&cfg)
            };
            let serialized = serde_json::to_string(to_persist)?;
            tx.execute(
                "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
                params![serialized],
            )?;
            tx.commit()?;
            *self.inner.config_cache.write() = Ok(to_persist.clone());
        }
        Ok((cfg, out))
    }

    pub fn update_config<T, F>(&self, mutate: F) -> Result<(AppConfig, T)>
    where
        F: FnOnce(&mut AppConfig) -> Result<T>,
    {
        self.update_config_if_changed(|cfg| Ok((true, mutate(cfg)?)))
    }
}
