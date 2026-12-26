use crate::db::{BlockingWriteDb, Database};
use tempfile::TempDir;

mod json_resilience;
mod nodes;
mod oversized_meta;
mod pool;
mod schema;
mod search_dedupe;

fn open_test_db(name: &str) -> (TempDir, Database) {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join(name)).unwrap();
    (tmp, db)
}

fn open_blocking_test_db(name: &str) -> (TempDir, BlockingWriteDb) {
    let (tmp, db) = open_test_db(name);
    (tmp, db.blocking())
}
