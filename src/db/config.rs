use super::{BlockingReadDb, BlockingWriteDb, Database};
use crate::models::{AppConfig, AuthConfig};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::Path;
use uuid::Uuid;

fn normalize_loaded_config_secrets(cfg: &mut AppConfig) -> bool {
    let mut updated = false;
    if cfg.auth.username.trim().is_empty() {
        tracing::warn!(
            "Persisted auth.username is empty or whitespace; repairing to default \"admin\""
        );
        cfg.auth.username = "admin".to_string();
        updated = true;
    }
    if cfg.auth.api_token.trim().is_empty() {
        cfg.auth.api_token = Uuid::new_v4().to_string();
        updated = true;
    }
    if cfg.server.gd_webhook_secret.trim().is_empty() {
        cfg.server.gd_webhook_secret = Uuid::new_v4().simple().to_string();
        updated = true;
    }
    if cfg.emby_webhook.callback_secret.trim().is_empty() {
        cfg.emby_webhook.callback_secret = Uuid::new_v4().simple().to_string();
        updated = true;
    }
    updated
}

impl Database {
    pub(super) fn load_or_init_config_on_conn(conn: &Connection) -> Result<AppConfig> {
        let raw: Option<String> = conn
            .query_row("SELECT val FROM app_kv WHERE key = 'config'", [], |r| {
                r.get(0)
            })
            .optional()?;
        match raw {
            Some(s) => {
                let mut cfg = serde_json::from_str::<AppConfig>(&s)
                    .context("Failed to deserialize persisted AppConfig from app_kv")?;
                if normalize_loaded_config_secrets(&mut cfg) {
                    let normalized = serde_json::to_string(&cfg)?;
                    conn.execute(
                        "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
                        params![normalized],
                    )?;
                }
                Ok(cfg)
            }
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

    #[cfg(test)]
    pub(crate) fn corrupt_kv_row_without_cache_for_test(&self, key: &str, val: &str) -> Result<()> {
        self.blocking()
            .corrupt_kv_row_without_cache_for_test(key, val)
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
}

impl BlockingWriteDb {
    #[allow(dead_code)]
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
                normalize_loaded_config_secrets(&mut cfg);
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
        let (changed, out) = mutate(&mut cfg)?;
        if changed || normalized {
            let serialized = serde_json::to_string(&cfg)?;
            tx.execute(
                "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
                params![serialized],
            )?;
            tx.commit()?;
            *self.inner.config_cache.write() = Ok(cfg.clone());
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

#[allow(dead_code)]
impl Database {
    pub async fn reload_config(&self) -> Result<AppConfig> {
        self.run_blocking_write(|db| db.reload_config()).await
    }

    pub async fn save_config(&self, cfg: &AppConfig) -> Result<()> {
        let cfg = cfg.clone();
        self.run_blocking_write(move |db| db.save_config(&cfg))
            .await
    }

    pub async fn update_config<T, F>(&self, mutate: F) -> Result<(AppConfig, T)>
    where
        T: Send + 'static,
        F: FnOnce(&mut AppConfig) -> Result<T> + Send + 'static,
    {
        self.run_blocking_write(move |db| db.update_config(mutate))
            .await
    }

    pub async fn update_config_if_changed<T, F>(&self, mutate: F) -> Result<(AppConfig, T)>
    where
        T: Send + 'static,
        F: FnOnce(&mut AppConfig) -> Result<(bool, T)> + Send + 'static,
    {
        self.run_blocking_write(move |db| db.update_config_if_changed(mutate))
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

    #[test]
    fn test_legacy_partial_config_open_and_reload_normalizes_missing_secrets() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("legacy_partial_cfg.db");
        let db = Database::open(&db_path).unwrap().blocking();

        let legacy_json = serde_json::json!({
            "auth": {
                "username": "legacy-op"
            },
            "server": {
                "public_url": "https://legacy.example.com"
            },
            "logging": {
                "log_level": "debug"
            },
            "emby_webhook": {
                "sync_delete_exclude_dirs": "/Keep"
            },
            "emby_servers": [
                {
                    "id": "emby-1",
                    "name": "Main Emby",
                    "enabled": true,
                    "host": "http://127.0.0.1:8096"
                }
            ],
            "outbound_webhooks": [
                {
                    "id": "wh-1",
                    "name": "Legacy Hook",
                    "enabled": true,
                    "url": "http://127.0.0.1:9999/hook"
                }
            ],
            "mount_checks": [
                {
                    "id": "chk-1",
                    "name": "Mount A"
                }
            ],
            "file_manager_roots": [
                {
                    "path": "/Media"
                }
            ]
        })
        .to_string();

        // Write legacy row directly to SQLite and verify reload_config populates defaults and secrets.
        db.corrupt_kv_for_test("config", &legacy_json).unwrap();
        let reloaded = db.reload_config().unwrap();
        assert!(reloaded.auth.enabled);
        assert_eq!(reloaded.auth.username, "legacy-op");
        assert!(!reloaded.auth.api_token.trim().is_empty());
        assert_eq!(reloaded.server.gd_webhook_path, "/gd-webhook");
        assert!(!reloaded.server.gd_webhook_secret.trim().is_empty());
        assert_eq!(reloaded.logging.log_level, "debug");
        assert!(reloaded.logging.log_save_enabled);
        assert_eq!(reloaded.logging.retention_days, 7);
        assert!(!reloaded.emby_webhook.callback_secret.trim().is_empty());
        assert!(reloaded.emby_webhook.push_library_new_to_notify);
        assert_eq!(reloaded.emby_servers.len(), 1);
        assert!(reloaded.emby_servers[0].api_key.is_empty());
        assert_eq!(reloaded.outbound_webhooks.len(), 1);
        assert_eq!(
            reloaded.outbound_webhooks[0].format,
            crate::models::WebhookFormat::NativeJson
        );
        assert_eq!(reloaded.mount_checks.len(), 1);
        assert!(reloaded.mount_checks[0].enabled);
        assert_eq!(reloaded.file_manager_roots.len(), 1);
        assert_eq!(reloaded.file_manager_roots[0].path, "/Media");

        // Reopen database with the raw legacy row still in app_kv to verify startup normalization and persistence.
        drop(db);
        let reopened = Database::open(&db_path).unwrap();
        let loaded = reopened.load_config().unwrap();
        assert!(!loaded.auth.api_token.trim().is_empty());
        assert!(!loaded.server.gd_webhook_secret.trim().is_empty());
        assert!(!loaded.emby_webhook.callback_secret.trim().is_empty());

        let token_after_first_open = loaded.auth.api_token.clone();
        let gd_secret_after_first_open = loaded.server.gd_webhook_secret.clone();
        let emby_secret_after_first_open = loaded.emby_webhook.callback_secret.clone();

        // A second reopen must preserve the normalized secrets persisted during the first startup.
        drop(reopened);
        let reopened_again = Database::open(&db_path).unwrap();
        let loaded_again = reopened_again.load_config().unwrap();
        assert_eq!(loaded_again.auth.api_token, token_after_first_open);
        assert_eq!(
            loaded_again.server.gd_webhook_secret,
            gd_secret_after_first_open
        );
        assert_eq!(
            loaded_again.emby_webhook.callback_secret,
            emby_secret_after_first_open
        );
    }

    #[test]
    fn test_update_config_is_atomic_and_respects_no_change_and_error_rollback() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("atomic_cfg.db");
        let db = Database::open(&db_path).unwrap().blocking();

        let (updated, tag) = db
            .update_config(|cfg| {
                cfg.logging.log_level = "debug".to_string();
                Ok("updated-level")
            })
            .unwrap();
        assert_eq!(tag, "updated-level");
        assert_eq!(updated.logging.log_level, "debug");
        assert_eq!(db.load_config().unwrap().logging.log_level, "debug");

        let raw_before = db.get_kv("config").unwrap().unwrap();
        let (unchanged, skipped) = db
            .update_config_if_changed(|cfg| {
                cfg.logging.log_level = "trace".to_string();
                Ok((false, "skipped"))
            })
            .unwrap();
        assert_eq!(skipped, "skipped");
        assert_eq!(unchanged.logging.log_level, "trace");
        assert_eq!(db.load_config().unwrap().logging.log_level, "debug");
        assert_eq!(
            db.get_kv("config").unwrap().as_deref(),
            Some(raw_before.as_str())
        );

        let err: Result<(AppConfig, ())> = db.update_config(|cfg| {
            cfg.logging.log_level = "warn".to_string();
            anyhow::bail!("simulated mutation failure")
        });
        assert!(err.is_err());
        assert_eq!(db.load_config().unwrap().logging.log_level, "debug");
        assert_eq!(
            db.get_kv("config").unwrap().as_deref(),
            Some(raw_before.as_str())
        );
    }

    #[test]
    fn test_startup_repairs_empty_and_whitespace_auth_username_preserving_credentials() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("repair_username.db");
        let db = Database::open(&db_path).unwrap().blocking();

        let mut cfg = db.load_config().unwrap();
        let saved_password = cfg.auth.password.clone();
        cfg.auth.api_token = "tok-preserve-on-repair".to_string();
        let saved_token = cfg.auth.api_token.clone();

        for bad_username in ["", " \t\n "] {
            cfg.auth.username = bad_username.to_string();
            let raw_broken = serde_json::to_string(&cfg).unwrap();
            db.corrupt_kv_for_test("config", &raw_broken).unwrap();

            // Reloading repairs the in-memory username while keeping credentials intact.
            let reloaded = db.reload_config().unwrap();
            assert_eq!(reloaded.auth.username, "admin");
            assert_eq!(reloaded.auth.password, saved_password);
            assert_eq!(reloaded.auth.api_token, saved_token);

            // Reopening persists the repaired username to SQLite without rotating credentials.
            let reopened = Database::open(&db_path).unwrap().blocking();
            let loaded = reopened.load_config().unwrap();
            assert_eq!(loaded.auth.username, "admin");
            assert_eq!(loaded.auth.password, saved_password);
            assert_eq!(loaded.auth.api_token, saved_token);

            let raw_persisted = reopened.get_kv("config").unwrap().unwrap();
            let parsed_persisted: AppConfig = serde_json::from_str(&raw_persisted).unwrap();
            assert_eq!(parsed_persisted.auth.username, "admin");
            assert_eq!(parsed_persisted.auth.password, saved_password);
            assert_eq!(parsed_persisted.auth.api_token, saved_token);
        }
    }

    #[tokio::test]
    async fn test_reload_config_serializes_under_writer_lock_without_stale_overwrite() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("reload_serialized.db");
        let db = Database::open(&db_path).unwrap();
        db.reset_query_stats();

        let (locked_tx, locked_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let db_writer = db.clone();
        let mut updated_cfg = db.load_config().unwrap();
        updated_cfg.logging.log_level = "debug".to_string();
        updated_cfg.server.debounce_seconds = 77;
        let serialized = serde_json::to_string(&updated_cfg).unwrap();

        let writer_thread = std::thread::spawn(move || {
            let writer_guard = db_writer.inner.writer.lock();
            let _ = locked_tx.send(());
            let _ = release_rx.recv();
            writer_guard
                .execute(
                    "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
                    params![serialized],
                )
                .unwrap();
        });
        locked_rx.await.unwrap();

        let db_reload = db.clone();
        let reload_task = tokio::spawn(async move { db_reload.reload_config().await });

        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        assert!(
            !reload_task.is_finished(),
            "reload_config must wait for lock_writer() instead of reading a stale reader snapshot"
        );

        release_tx.send(()).unwrap();
        writer_thread.join().unwrap();

        let reloaded = reload_task.await.unwrap().unwrap();
        assert_eq!(reloaded.logging.log_level, "debug");
        assert_eq!(reloaded.server.debounce_seconds, 77);
        assert_eq!(db.load_config().unwrap().logging.log_level, "debug");
        assert_eq!(db.load_config().unwrap().server.debounce_seconds, 77);
        assert!(
            db.query_stats().blocking_write_calls >= 1,
            "Database::reload_config must route through run_blocking_write"
        );

        // Concurrent saves and reloads must leave config_cache aligned with SQLite.
        let mut handles = Vec::new();
        for idx in 1u64..=20 {
            let db_w = db.clone();
            handles.push(tokio::spawn(async move {
                db_w.update_config(move |cfg| {
                    cfg.server.debounce_seconds = 100 + idx;
                    Ok(())
                })
                .await
                .unwrap();
            }));
            let db_r = db.clone();
            handles.push(tokio::spawn(async move {
                db_r.reload_config().await.unwrap();
            }));
        }
        for handle in handles {
            handle.await.unwrap();
        }

        let cached = db.load_config().unwrap();
        let persisted_raw = db.get_kv("config").await.unwrap().unwrap();
        let persisted: AppConfig = serde_json::from_str(&persisted_raw).unwrap();
        assert_eq!(
            cached.server.debounce_seconds,
            persisted.server.debounce_seconds
        );
    }
}
