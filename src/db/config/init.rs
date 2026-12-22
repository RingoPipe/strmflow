use crate::db::Database;
use crate::models::{AppConfig, AuthConfig};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

pub(super) fn normalize_loaded_config_secrets(cfg: &mut AppConfig) -> bool {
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
    pub(in crate::db) fn load_or_init_config_on_conn(conn: &Connection) -> Result<AppConfig> {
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
    pub(in crate::db) fn persist_config_on_conn(
        conn: &Connection,
        cfg: &AppConfig,
    ) -> Result<AppConfig> {
        let s = serde_json::to_string(cfg)?;
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('config', ?1)",
            params![s],
        )?;
        Ok(cfg.clone())
    }
}
