use crate::db::{BlockingWriteDb, Database};
use tempfile::TempDir;

mod batch_writes;
mod path_lookup;
mod self_uploads;
mod subtree_mutations;
mod subtree_queries;

fn open_test_db(name: &str) -> (TempDir, Database) {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join(name)).unwrap();
    (tmp, db)
}

fn open_blocking_test_db(name: &str) -> (TempDir, BlockingWriteDb) {
    let (tmp, db) = open_test_db(name);
    (tmp, db.blocking())
}
