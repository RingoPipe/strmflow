use super::super::types::DriveActiveScan;
use anyhow::Result;
use rusqlite::{params, Connection};
use std::collections::HashMap;

#[derive(Default)]
struct ActiveScanAccumulator {
    root_node: Option<(String, String)>,
    dir_info: HashMap<String, (String, String)>,
    direct_child_counts: HashMap<String, usize>,
    file_bearing_parents: Vec<String>,
    duplicate_ids: Vec<String>,

    has_cur_parent: bool,
    cur_parent_id: String,
    cur_parent_child_count: usize,
    cur_parent_has_file: bool,

    has_prev: bool,
    prev_name: String,
    prev_is_dir: bool,
    prev_id: String,
    prev_pushed: bool,
}

impl ActiveScanAccumulator {
    fn flush_current_parent(&mut self) {
        if self.has_cur_parent && !self.cur_parent_id.is_empty() {
            self.direct_child_counts
                .insert(self.cur_parent_id.clone(), self.cur_parent_child_count);
            if self.cur_parent_has_file {
                self.file_bearing_parents.push(self.cur_parent_id.clone());
            }
        }
    }

    fn record_row(&mut self, drive_id: &str, parent_id: &str, name: &str, is_dir: bool, id: &str) {
        if id == drive_id {
            self.root_node = Some((parent_id.to_string(), name.to_string()));
            return;
        }

        if !self.has_cur_parent || parent_id != self.cur_parent_id.as_str() {
            self.flush_current_parent();
            self.cur_parent_id.clear();
            self.cur_parent_id.push_str(parent_id);
            self.cur_parent_child_count = 0;
            self.cur_parent_has_file = false;
            self.has_cur_parent = true;
            self.has_prev = false;
        }
        self.cur_parent_child_count = self.cur_parent_child_count.saturating_add(1);
        if is_dir {
            self.dir_info
                .insert(id.to_string(), (parent_id.to_string(), name.to_string()));
        } else {
            self.cur_parent_has_file = true;
        }

        if self.has_prev && self.prev_is_dir == is_dir && self.prev_name.as_str() == name {
            if !self.prev_pushed {
                self.duplicate_ids.push(self.prev_id.clone());
                self.prev_pushed = true;
            }
            self.duplicate_ids.push(id.to_string());
        } else {
            self.prev_name.clear();
            self.prev_name.push_str(name);
            self.prev_is_dir = is_dir;
            self.prev_id.clear();
            self.prev_id.push_str(id);
            self.prev_pushed = false;
            self.has_prev = true;
        }
    }

    fn finish(mut self) -> DriveActiveScan {
        if self.has_cur_parent && !self.cur_parent_id.is_empty() {
            if self.cur_parent_has_file {
                self.direct_child_counts
                    .insert(self.cur_parent_id.clone(), self.cur_parent_child_count);
                self.file_bearing_parents.push(self.cur_parent_id);
            } else {
                self.direct_child_counts
                    .insert(self.cur_parent_id, self.cur_parent_child_count);
            }
        }
        DriveActiveScan {
            root_node: self.root_node,
            dir_info: self.dir_info,
            direct_child_counts: self.direct_child_counts,
            file_bearing_parents: self.file_bearing_parents,
            duplicate_ids: self.duplicate_ids,
        }
    }
}

pub(in super::super) fn scan_drive_active_index(
    conn: &Connection,
    drive_id: &str,
) -> Result<DriveActiveScan> {
    let mut stmt = conn.prepare_cached(
        "SELECT parent_id, name, is_dir, id
         FROM gd_nodes INDEXED BY idx_nodes_drive_active_parent_name_dir
         WHERE drive_id = ?1 AND trashed = 0
         ORDER BY parent_id, name, is_dir",
    )?;
    let mut rows = stmt.query(params![drive_id])?;
    let mut acc = ActiveScanAccumulator::default();

    while let Some(row) = rows.next()? {
        let parent_id = row.get_ref(0)?.as_str()?;
        let name = row.get_ref(1)?.as_str()?;
        let is_dir = row.get_ref(2)?.as_i64()? != 0;
        let id = row.get_ref(3)?.as_str()?;
        acc.record_row(drive_id, parent_id, name, is_dir, id);
    }

    Ok(acc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulator_groups_duplicates_and_tracks_parents() {
        let mut acc = ActiveScanAccumulator::default();
        acc.record_row("drv1", "", "Root", true, "drv1");
        acc.record_row("drv1", "drv1", "Movies", true, "dir1");
        acc.record_row("drv1", "dir1", "dup.mkv", false, "f1");
        acc.record_row("drv1", "dir1", "dup.mkv", false, "f2");
        acc.record_row("drv1", "dir1", "dup.mkv", false, "f3");
        acc.record_row("drv1", "dir1", "dup.mkv", true, "d_same_name");
        acc.record_row("drv1", "dir1", "unique.mkv", false, "f4");

        let scan = acc.finish();
        assert_eq!(scan.root_node, Some(("".to_string(), "Root".to_string())));
        assert_eq!(scan.direct_child_counts.get("drv1"), Some(&1));
        assert_eq!(scan.direct_child_counts.get("dir1"), Some(&5));
        assert_eq!(scan.file_bearing_parents, vec!["dir1".to_string()]);
        assert_eq!(scan.duplicate_ids, vec!["f1", "f2", "f3"]);
        assert!(scan.dir_info.contains_key("dir1"));
        assert!(scan.dir_info.contains_key("d_same_name"));
    }

    #[test]
    fn accumulator_handles_empty_root_only_empty_parent_and_dir_only_parents() {
        let empty = ActiveScanAccumulator::default().finish();
        assert_eq!(empty.root_node, None);
        assert!(empty.dir_info.is_empty());
        assert!(empty.direct_child_counts.is_empty());
        assert!(empty.file_bearing_parents.is_empty());
        assert!(empty.duplicate_ids.is_empty());

        let mut root_only = ActiveScanAccumulator::default();
        root_only.record_row("drv1", "", "Root", true, "drv1");
        let root_scan = root_only.finish();
        assert_eq!(
            root_scan.root_node,
            Some((String::new(), "Root".to_string()))
        );
        assert!(root_scan.dir_info.is_empty());
        assert!(root_scan.direct_child_counts.is_empty());

        let mut acc = ActiveScanAccumulator::default();
        // Empty parent_id non-root duplicates must still be captured without inserting "" into child counts.
        acc.record_row("drv1", "", "orphan.mkv", false, "o1");
        acc.record_row("drv1", "", "orphan.mkv", false, "o2");
        // Directory-only parent transitions into a second parent.
        acc.record_row("drv1", "dir_only_parent", "Season 1", true, "s1a");
        acc.record_row("drv1", "dir_only_parent", "Season 1", true, "s1b");
        acc.record_row("drv1", "dir_only_tail", "EmptySub", true, "es1");

        let scan = acc.finish();
        assert!(!scan.direct_child_counts.contains_key(""));
        assert_eq!(scan.direct_child_counts.get("dir_only_parent"), Some(&2));
        assert_eq!(scan.direct_child_counts.get("dir_only_tail"), Some(&1));
        assert!(scan.file_bearing_parents.is_empty());
        assert_eq!(scan.duplicate_ids, vec!["o1", "o2", "s1a", "s1b"]);
    }
}
