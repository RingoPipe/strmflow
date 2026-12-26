use crate::db::Database;
use anyhow::Result;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::collections::HashSet;

pub(in crate::db) const SCHEMA_VERSION: i32 = 8;

pub(in crate::db) struct SchemaMigration {
    pub(in crate::db) version: i32,
    pub(in crate::db) apply: fn(&Transaction<'_>) -> Result<()>,
}

const GD_DRIVES_INCREMENTAL_COLUMNS: &[(&str, &str)] = &[
    (
        "remark",
        "ALTER TABLE gd_drives ADD COLUMN remark TEXT NOT NULL DEFAULT ''",
    ),
    (
        "pool_id",
        "ALTER TABLE gd_drives ADD COLUMN pool_id TEXT NOT NULL DEFAULT ''",
    ),
    (
        "pull_concurrency_mode",
        "ALTER TABLE gd_drives ADD COLUMN pull_concurrency_mode TEXT NOT NULL DEFAULT 'auto'",
    ),
    (
        "pull_concurrency",
        "ALTER TABLE gd_drives ADD COLUMN pull_concurrency INTEGER NOT NULL DEFAULT 0",
    ),
    (
        "pull_calibrated_at",
        "ALTER TABLE gd_drives ADD COLUMN pull_calibrated_at TEXT",
    ),
    (
        "watch_account_id",
        "ALTER TABLE gd_drives ADD COLUMN watch_account_id TEXT NOT NULL DEFAULT ''",
    ),
    (
        "pull_stream_cap",
        "ALTER TABLE gd_drives ADD COLUMN pull_stream_cap INTEGER NOT NULL DEFAULT 0",
    ),
];

const GD_DRIVES_V8_PROVIDER_COLUMNS: &[(&str, &str)] = &[
    (
        "provider_type",
        "ALTER TABLE gd_drives ADD COLUMN provider_type TEXT NOT NULL DEFAULT 'google_drive'",
    ),
    (
        "provider_config_json",
        "ALTER TABLE gd_drives ADD COLUMN provider_config_json TEXT NOT NULL DEFAULT '{}'",
    ),
];

const SCHEMA_MIGRATIONS: &[SchemaMigration] = &[
    SchemaMigration {
        version: 1,
        apply: Database::apply_base_schema_migration,
    },
    SchemaMigration {
        version: 2,
        apply: Database::apply_incremental_column_migrations,
    },
    SchemaMigration {
        version: 3,
        apply: Database::backfill_media_activity,
    },
    SchemaMigration {
        version: 4,
        apply: Database::apply_task_delete_events_migration,
    },
    SchemaMigration {
        version: 5,
        apply: Database::apply_ignored_oversized_meta_migration,
    },
    SchemaMigration {
        version: 6,
        apply: Database::apply_cross_drive_move_stash_migration,
    },
    SchemaMigration {
        version: 7,
        apply: Database::apply_media_catalog_v7_migration,
    },
    SchemaMigration {
        version: SCHEMA_VERSION,
        apply: Database::apply_cloud_source_v8_migration,
    },
];

impl Database {
    pub(in crate::db) fn migrate_on_conn(conn: &mut Connection) -> Result<bool> {
        Self::run_migrations(conn, SCHEMA_MIGRATIONS)?;
        let fts5_trigram_enabled = Self::init_gd_nodes_fts5(conn);
        Ok(fts5_trigram_enabled)
    }

    pub(in crate::db) fn run_migrations(
        conn: &mut Connection,
        migrations: &[SchemaMigration],
    ) -> Result<()> {
        let current_version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if current_version < 0 {
            anyhow::bail!(
                "Database schema version {} is invalid (must be non-negative). Restore a valid database backup.",
                current_version
            );
        }
        let mut prev_version = 0i32;
        for step in migrations {
            if step.version <= 0 || step.version <= prev_version {
                anyhow::bail!(
                    "Invalid migration sequence: version {} must be strictly greater than {}",
                    step.version,
                    prev_version
                );
            }
            prev_version = step.version;
        }
        let max_supported_version = prev_version;
        if current_version > max_supported_version {
            anyhow::bail!(
                "Database schema version {} is newer than this StrmFlow binary supports (max supported version: {}). Upgrade StrmFlow or restore a compatible database backup.",
                current_version,
                max_supported_version
            );
        }
        for step in migrations {
            if current_version < step.version {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                (step.apply)(&tx)?;
                tx.execute_batch(&format!("PRAGMA user_version = {}", step.version))?;
                tx.commit()?;
            }
        }
        Ok(())
    }

    fn apply_base_schema_migration(tx: &Transaction<'_>) -> Result<()> {
        Self::apply_base_schema_ddl(tx)?;
        tx.execute("DROP INDEX IF EXISTS idx_nodes_drive_parent_name", [])?;
        Ok(())
    }

    fn apply_incremental_column_migrations(tx: &Transaction<'_>) -> Result<()> {
        Self::apply_gd_drives_column_migrations(tx, GD_DRIVES_INCREMENTAL_COLUMNS)
    }

    fn apply_cloud_source_v8_migration(tx: &Transaction<'_>) -> Result<()> {
        Self::apply_gd_drives_column_migrations(tx, GD_DRIVES_V8_PROVIDER_COLUMNS)
    }

    pub(in crate::db) fn apply_gd_drives_column_migrations(
        tx: &Transaction<'_>,
        columns: &[(&str, &str)],
    ) -> Result<()> {
        let existing_cols = {
            let mut stmt = tx.prepare("PRAGMA table_info(gd_drives)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            rows.collect::<std::result::Result<HashSet<_>, _>>()?
        };
        for (col_name, alter_sql) in columns {
            if !existing_cols.contains(*col_name) {
                tx.execute(alter_sql, [])?;
            }
        }
        Ok(())
    }
}
