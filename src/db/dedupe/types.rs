use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashMap;

pub(super) const MAX_RETURNED_GROUPS: usize = 500;

pub(super) struct ReadSnapshotGuard<'a> {
    conn: &'a Connection,
    finished: bool,
}

impl<'a> ReadSnapshotGuard<'a> {
    pub(super) fn begin(conn: &'a Connection) -> Result<Self> {
        conn.execute_batch("BEGIN DEFERRED")?;
        Ok(Self {
            conn,
            finished: false,
        })
    }

    pub(super) fn commit(mut self) -> Result<()> {
        self.conn.execute_batch("COMMIT")?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for ReadSnapshotGuard<'_> {
    fn drop(&mut self) {
        if !self.finished && !self.conn.is_autocommit() {
            if let Err(err) = self.conn.execute_batch("ROLLBACK") {
                tracing::warn!("Failed to roll back dedupe read snapshot transaction: {err}");
            }
        }
    }
}

pub(super) struct DuplicateMemberRow {
    pub(super) id: String,
    pub(super) mime_type: String,
    pub(super) is_dir: bool,
    pub(super) size: i64,
    pub(super) md5_checksum: String,
    pub(super) modified_time: i64,
    pub(super) shortcut_target_id: String,
}

impl DuplicateMemberRow {
    pub(super) fn is_zero_byte(&self) -> bool {
        !self.is_dir
            && self.size == 0
            && !self.mime_type.starts_with("application/vnd.google-apps.")
            && self.shortcut_target_id.is_empty()
    }
}

pub(super) struct CandidateGroup {
    pub(super) parent_id: String,
    pub(super) name: String,
    pub(super) is_dir: bool,
    pub(super) conflict_kind: &'static str,
    pub(super) prio: u8,
    pub(super) count: usize,
    pub(super) parent_path: String,
    pub(super) members: Vec<DuplicateMemberRow>,
}

pub(super) struct DriveActiveScan {
    pub(super) root_node: Option<(String, String)>,
    pub(super) dir_info: HashMap<String, (String, String)>,
    pub(super) direct_child_counts: HashMap<String, usize>,
    pub(super) file_bearing_parents: Vec<String>,
    pub(super) duplicate_ids: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(
        is_dir: bool,
        size: i64,
        mime_type: &str,
        shortcut_target_id: &str,
    ) -> DuplicateMemberRow {
        DuplicateMemberRow {
            id: "n1".to_string(),
            mime_type: mime_type.to_string(),
            is_dir,
            size,
            md5_checksum: String::new(),
            modified_time: 100,
            shortcut_target_id: shortcut_target_id.to_string(),
        }
    }

    #[test]
    fn duplicate_member_row_is_zero_byte_filters_dirs_shortcuts_and_google_apps() {
        assert!(member(false, 0, "video/x-matroska", "").is_zero_byte());
        assert!(member(false, 0, "", "").is_zero_byte());
        assert!(!member(true, 0, "application/vnd.google-apps.folder", "").is_zero_byte());
        assert!(!member(true, 0, "video/x-matroska", "").is_zero_byte());
        assert!(!member(false, 1, "video/x-matroska", "").is_zero_byte());
        assert!(!member(false, -1, "video/x-matroska", "").is_zero_byte());
        assert!(!member(false, 0, "application/vnd.google-apps.document", "").is_zero_byte());
        assert!(!member(false, 0, "application/vnd.google-apps.shortcut", "").is_zero_byte());
        assert!(!member(false, 0, "video/x-matroska", "target_123").is_zero_byte());
    }

    #[test]
    fn read_snapshot_guard_commits_rolls_back_on_drop_and_rejects_nested_begin() {
        let conn = Connection::open_in_memory().expect("open in-memory sqlite");
        assert!(conn.is_autocommit());

        let tx = ReadSnapshotGuard::begin(&conn).expect("begin snapshot tx");
        assert!(!conn.is_autocommit());
        assert!(
            ReadSnapshotGuard::begin(&conn).is_err(),
            "nested BEGIN DEFERRED on active tx must fail"
        );
        tx.commit().expect("commit snapshot tx");
        assert!(conn.is_autocommit());

        {
            let _uncommitted = ReadSnapshotGuard::begin(&conn).expect("begin rollback tx");
            assert!(!conn.is_autocommit());
        }
        assert!(
            conn.is_autocommit(),
            "dropping ReadSnapshotGuard without commit must rollback"
        );

        // If SQLite already exited the transaction before drop, Drop must stay a clean no-op.
        {
            let _already_rolled_back =
                ReadSnapshotGuard::begin(&conn).expect("begin tx for manual rollback");
            conn.execute_batch("ROLLBACK").expect("manual rollback");
            assert!(conn.is_autocommit());
        }
        assert!(conn.is_autocommit());

        // If COMMIT fails, Drop must still roll back so the connection returns to autocommit.
        conn.execute_batch("CREATE TABLE t_fk_p(id INTEGER PRIMARY KEY); CREATE TABLE t_fk_c(p INTEGER REFERENCES t_fk_p(id) DEFERRABLE INITIALLY DEFERRED); PRAGMA foreign_keys = ON;")
            .expect("setup deferred fk tables");
        let tx_fail = ReadSnapshotGuard::begin(&conn).expect("begin deferred fk tx");
        conn.execute("INSERT INTO t_fk_c(p) VALUES (999)", [])
            .expect("insert deferred fk violation");
        assert!(
            tx_fail.commit().is_err(),
            "commit must fail on deferred foreign key violation"
        );
        assert!(
            conn.is_autocommit(),
            "failed commit must roll back on drop so pooled connection is reusable"
        );
    }
}
