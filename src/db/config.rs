use super::{BlockingReadDb, BlockingWriteDb, Database};
use crate::models::{AppConfig, AuthConfig};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

impl Database {
    pub(super) fn load_or_init_config_on_conn(conn: &Connection) -> Result<AppConfig> {
        let raw: Option<String> = conn
            .query_row("SELECT val FROM app_kv WHERE key = 'config'", [], |r| {
                r.get(0)
            })
            .optional()?;
        match raw {
            Some(s) => serde_json::from_str::<AppConfig>(&s)
                .context("Failed to deserialize persisted AppConfig from app_kv"),
            None => {
                let (auth, generated_password) = AuthConfig::new_initial_from_env();
                let cfg = AppConfig::with_auth(auth);
                let s = serde_json::to_string(&cfg)?;
                conn.execute(
                    "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
                    params![s],
                )?;
                if let Some(initial_password) = generated_password {
                    tracing::warn!(
                        "Initialized first-run StrmFlow admin credentials (username: {}, password: {}). Save this password and change it after signing in.",
                        cfg.auth.username,
                        initial_password
                    );
                }
                Ok(cfg)
            }
        }
    }

    #[cfg(test)]
    pub(super) fn persist_config_on_conn(conn: &Connection, cfg: &AppConfig) -> Result<AppConfig> {
        let s = serde_json::to_string(cfg)?;
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
            params![s],
        )?;
        Ok(cfg.clone())
    }

    pub fn load_config(&self) -> Result<AppConfig> {
        match &*self.inner.config_cache.read() {
            Ok(cfg) => Ok(cfg.clone()),
            Err(err) => Err(anyhow::anyhow!("{}", err)),
        }
    }

    #[cfg(test)]
    pub(crate) fn corrupt_kv_for_test(&self, key: &str, val: &str) -> Result<()> {
        self.blocking().corrupt_kv_for_test(key, val)
    }
}

impl BlockingReadDb {
    #[allow(dead_code)]
    pub fn load_config(&self) -> Result<AppConfig> {
        match &*self.inner.config_cache.read() {
            Ok(cfg) => Ok(cfg.clone()),
            Err(err) => Err(anyhow::anyhow!("{}", err)),
        }
    }

    #[allow(dead_code)]
    pub fn data_dir(&self) -> Option<&Path> {
        self.inner.data_dir.as_deref()
    }

    #[allow(dead_code)]
    pub fn reload_config(&self) -> Result<AppConfig> {
        let conn = self.read_conn();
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
            Ok(cfg) => {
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
}

impl BlockingWriteDb {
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
}

impl BlockingReadDb {
    pub fn get_kv(&self, key: &str) -> Result<Option<String>> {
        let conn = self.read_conn();
        conn.query_row("SELECT val FROM app_kv WHERE key = ?1", params![key], |r| {
            r.get(0)
        })
        .optional()
        .map_err(Into::into)
    }
}

impl BlockingWriteDb {
    pub fn set_kv(&self, key: &str, val: &str) -> Result<()> {
        let parsed_config = if key == "config" {
            Some(
                serde_json::from_str::<AppConfig>(val)
                    .context("Failed to deserialize AppConfig for key 'config'")?,
            )
        } else {
            None
        };
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES (?1, ?2)",
            params![key, val],
        )?;
        if let Some(cfg) = parsed_config {
            *self.inner.config_cache.write() = Ok(cfg);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn corrupt_kv_for_test(&self, key: &str, val: &str) -> Result<()> {
        {
            let conn = self.inner.writer.lock();
            conn.execute(
                "INSERT OR REPLACE INTO app_kv (key, val) VALUES (?1, ?2)",
                params![key, val],
            )?;
        }
        if key == "config" {
            let _ = self.reload_config();
        }
        Ok(())
    }
}

#[allow(dead_code)]
impl Database {
    pub async fn reload_config(&self) -> Result<AppConfig> {
        self.run_blocking(|db| db.reload_config()).await
    }

    pub async fn save_config(&self, cfg: &AppConfig) -> Result<()> {
        let cfg = cfg.clone();
        self.run_blocking_write(move |db| db.save_config(&cfg))
            .await
    }

    pub async fn get_kv(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_string();
        self.run_blocking(move |db| db.get_kv(&key)).await
    }

    pub async fn set_kv(&self, key: &str, val: &str) -> Result<()> {
        let key = key.to_string();
        let val = val.to_string();
        self.run_blocking_write(move |db| db.set_kv(&key, &val))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::is_password_hashed;
    use tempfile::TempDir;

    #[test]
    fn test_save_config_immediately_updates_cached_load_config() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("cfg_cache.db");
        let db = Database::open(&db_path).unwrap().blocking();

        let mut cfg = db.load_config().unwrap();
        assert!(cfg.auth.enabled);
        assert!(is_password_hashed(&cfg.auth.password));
        assert_ne!(cfg.auth.password, "admin123");
        cfg.auth.username = "operator".to_string();
        cfg.auth.api_token = "tok_secret_123".to_string();
        cfg.server.gd_webhook_path = "/custom-hook".to_string();

        db.save_config(&cfg).unwrap();

        // Immediate in-memory cache update (even while writer mutex is held).
        let _writer_guard = db.inner.writer.lock();
        let loaded = db.load_config().unwrap();
        assert!(loaded.auth.enabled);
        assert_eq!(loaded.auth.username, "operator");
        assert_eq!(loaded.auth.api_token, "tok_secret_123");
        assert_eq!(loaded.server.gd_webhook_path, "/custom-hook");
        drop(_writer_guard);

        // Verify persisted to SQLite on reopen.
        let reopened = Database::open(&db_path).unwrap();
        let loaded_reopened = reopened.load_config().unwrap();
        assert!(loaded_reopened.auth.enabled);
        assert_eq!(loaded_reopened.auth.username, "operator");
        assert_eq!(loaded_reopened.server.gd_webhook_path, "/custom-hook");
    }

    #[test]
    fn test_corrupt_config_json_propagates_error_instead_of_default() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("corrupt_cfg.db");
        let db = Database::open(&db_path).unwrap().blocking();

        // Corrupting the persisted config directly in SQLite must cause load_config() and reload_config() to fail closed.
        db.corrupt_kv_for_test("config", "{not valid json").unwrap();
        assert!(db.load_config().is_err());
        assert!(db.reload_config().is_err());

        // Reopening a DB with corrupt config JSON must also return an error instead of resetting defaults.
        drop(db);
        assert!(Database::open(&db_path).is_err());
    }

    #[test]
    fn test_set_kv_rejects_invalid_config_without_mutating_db_or_cache() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("set_kv_validate.db"))
            .unwrap()
            .blocking();

        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_level = "debug".to_string();
        db.save_config(&cfg).unwrap();

        let before_raw = db.get_kv("config").unwrap().unwrap();
        assert_eq!(db.load_config().unwrap().logging.log_level, "debug");

        // Invalid config JSON must error and leave both app_kv and config_cache unchanged.
        let err = db.set_kv("config", "{not valid app config json");
        assert!(err.is_err(), "set_kv must reject invalid AppConfig JSON");
        assert_eq!(db.load_config().unwrap().logging.log_level, "debug");
        assert_eq!(
            db.get_kv("config").unwrap().as_deref(),
            Some(before_raw.as_str())
        );

        // Valid config JSON must update both app_kv and config_cache atomically.
        cfg.logging.log_level = "quiet".to_string();
        let valid_json = serde_json::to_string(&cfg).unwrap();
        db.set_kv("config", &valid_json).unwrap();
        assert_eq!(db.load_config().unwrap().logging.log_level, "quiet");
        assert_eq!(
            db.get_kv("config").unwrap().as_deref(),
            Some(valid_json.as_str())
        );
    }
}
