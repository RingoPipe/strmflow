use crate::db::Connection;
use std::collections::HashSet;

mod fts5_bulk_rebuild;
mod fts5_recovery;
mod fts5_triggers;
mod migrations;
mod rollbacks;

const LEGACY_GD_NODES_TABLE_SQL: &str = "CREATE TABLE gd_nodes (
    id TEXT PRIMARY KEY,
    drive_id TEXT NOT NULL,
    parent_id TEXT NOT NULL,
    name TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    is_dir INTEGER NOT NULL,
    size INTEGER NOT NULL DEFAULT 0,
    md5_checksum TEXT NOT NULL DEFAULT '',
    modified_time INTEGER NOT NULL DEFAULT 0,
    shortcut_target_id TEXT NOT NULL DEFAULT '',
    shortcut_target_mime TEXT NOT NULL DEFAULT '',
    trashed INTEGER NOT NULL DEFAULT 0
);";

fn read_user_version(conn: &Connection) -> i32 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

fn gd_drives_columns(conn: &Connection) -> HashSet<String> {
    let mut stmt = conn.prepare("PRAGMA table_info(gd_drives)").unwrap();
    stmt.query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

fn list_fts5_triggers(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'trigger' AND name LIKE 'gd_nodes_fts_%'
             ORDER BY name ASC",
        )
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

fn sqlite_object_exists(conn: &Connection, object_type: &str, name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)",
        rusqlite::params![object_type, name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap()
        != 0
}
