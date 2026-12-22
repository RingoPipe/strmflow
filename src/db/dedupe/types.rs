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
        self.finished = true;
        self.conn.execute_batch("COMMIT")?;
        Ok(())
    }
}

impl Drop for ReadSnapshotGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.conn.execute_batch("ROLLBACK");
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
