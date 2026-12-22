use crate::db::Database;
use crate::models::{is_password_hashed, AppConfig};
use anyhow::Result;
use rusqlite::params;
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
