use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

pub(in crate::db) const READER_POOL_SIZE: usize = 6;

pub(in crate::db) fn open_writer_connection(path: &Path) -> Result<Connection> {
    let writer = Connection::open(path)
        .with_context(|| format!("Failed to open SQLite DB at {}", path.display()))?;
    writer.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA journal_size_limit = 67108864;
         PRAGMA synchronous = FULL;
         PRAGMA foreign_keys = ON;
         PRAGMA recursive_triggers = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -32000;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(writer)
}

pub(in crate::db) fn open_reader_connections(path: &Path, count: usize) -> Result<Vec<Connection>> {
    let mut reader_conns = Vec::with_capacity(count);
    for _ in 0..count {
        let rconn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("Failed to open read-only SQLite DB at {}", path.display()))?;
        rconn.execute_batch(
            "PRAGMA query_only = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -16000;",
        )?;
        reader_conns.push(rconn);
    }
    Ok(reader_conns)
}
