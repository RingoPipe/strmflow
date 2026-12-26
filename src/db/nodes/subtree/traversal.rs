use super::super::map_cloud_node_row;
use super::helpers::{
    query_active_descendants_for_dirs, query_direct_children_for_parents,
    query_matching_children_for_parents,
};
use crate::db::{BlockingReadDb, Database};
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use std::collections::{HashMap, HashSet, VecDeque};

impl BlockingReadDb {
    /// Loads a consistent point-in-time WAL snapshot of active nodes scoped to `rel_segments`.
    ///
    /// Runs all lookups inside one deferred read transaction on the read-only pool connection so
    /// callers do not need to hold `lock_for_drive` while reading. When `rel_segments` is empty,
    /// returns the full active drive node set inside the same snapshot transaction.
    pub fn list_drive_nodes_for_scope(
        &self,
        drive_id: &str,
        rel_segments: &[&str],
    ) -> Result<Vec<CloudNode>> {
        let mut conn = self.read_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;

        if rel_segments.is_empty() {
            let all_nodes = Self::list_all_drive_nodes_on_conn(&tx, drive_id)?;
            tx.commit()?;
            return Ok(all_nodes);
        }

        let Some(root_node) = tx
            .prepare_cached(
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE id = ?1 AND drive_id = ?1 AND trashed = 0",
            )?
            .query_row(params![drive_id], map_cloud_node_row)
            .optional()?
        else {
            tx.commit()?;
            return Ok(Vec::new());
        };

        let mut nodes_by_id: HashMap<String, CloudNode> = HashMap::new();
        nodes_by_id.insert(root_node.id.clone(), root_node);

        let mut current_parent_ids: Vec<String> = vec![drive_id.to_string()];
        let last_idx = rel_segments.len() - 1;

        for seg in &rel_segments[..last_idx] {
            let matched_dirs =
                query_matching_children_for_parents(&tx, drive_id, &current_parent_ids, seg, true)?;
            if matched_dirs.is_empty() {
                tx.commit()?;
                return Ok(Vec::new());
            }
            let mut next_parents = Vec::with_capacity(matched_dirs.len());
            let mut seen_next: HashSet<String> = HashSet::with_capacity(matched_dirs.len());
            for node in matched_dirs {
                if seen_next.insert(node.id.clone()) {
                    next_parents.push(node.id.clone());
                }
                nodes_by_id.insert(node.id.clone(), node);
            }
            current_parent_ids = next_parents;
        }

        let final_seg = rel_segments[last_idx];
        let matched_targets = query_matching_children_for_parents(
            &tx,
            drive_id,
            &current_parent_ids,
            final_seg,
            false,
        )?;
        if matched_targets.is_empty() {
            tx.commit()?;
            return Ok(Vec::new());
        }

        let mut matched_dir_ids: Vec<String> = Vec::new();
        let mut seen_dir_ids: HashSet<String> = HashSet::new();
        let mut matched_file_count = 0usize;
        let mut file_parent_ids: Vec<String> = Vec::new();
        let mut seen_file_parents: HashSet<String> = HashSet::new();

        for node in matched_targets {
            if node.is_dir {
                if seen_dir_ids.insert(node.id.clone()) {
                    matched_dir_ids.push(node.id.clone());
                }
            } else {
                matched_file_count += 1;
                if seen_file_parents.insert(node.parent_id.clone()) {
                    file_parent_ids.push(node.parent_id.clone());
                }
            }
            nodes_by_id.insert(node.id.clone(), node);
        }

        // Load direct siblings of the parent folder when multiple files match the final segment
        // so RenameKeepAll preserves exact sibling filename collision checks.
        if matched_file_count >= 2 && !file_parent_ids.is_empty() {
            for sibling in query_direct_children_for_parents(&tx, drive_id, &file_parent_ids)? {
                nodes_by_id.entry(sibling.id.clone()).or_insert(sibling);
            }
        }

        if !matched_dir_ids.is_empty() {
            for desc in query_active_descendants_for_dirs(&tx, drive_id, &matched_dir_ids)? {
                nodes_by_id.entry(desc.id.clone()).or_insert(desc);
            }
        }

        tx.commit()?;
        Ok(nodes_by_id.into_values().collect())
    }

    pub fn count_subtree_files(&self, folder_id: &str) -> Result<usize> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT id, is_dir FROM gd_nodes WHERE id = ?1
                UNION
                SELECT g.id, g.is_dir
                FROM sub s
                CROSS JOIN gd_nodes g
                WHERE s.is_dir = 1 AND g.parent_id = s.id
             )
             SELECT COUNT(*) FROM sub WHERE is_dir = 0",
        )?;
        let file_count: i64 = stmt.query_row(params![folder_id], |r| r.get(0))?;
        Ok(usize::try_from(file_count.max(0)).unwrap_or(usize::MAX))
    }

    pub fn list_active_descendants_for_dirs(
        &self,
        drive_id: &str,
        dir_ids: &[String],
    ) -> Result<Vec<CloudNode>> {
        if dir_ids.is_empty() {
            return Ok(Vec::new());
        }
        #[cfg(test)]
        self.inner
            .query_stats
            .list_active_descendants_for_dirs_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let conn = self.read_conn()?;
        query_active_descendants_for_dirs(&conn, drive_id, dir_ids)
    }

    pub fn list_subtree_files_with_rel_path(
        &self,
        drive_id: &str,
        root_folder_id: &str,
    ) -> Result<Vec<(CloudNode, String)>> {
        if drive_id.is_empty() || root_folder_id.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT g.id, g.is_dir
                FROM gd_nodes g
                WHERE g.drive_id = ?1 AND g.parent_id = ?2 AND g.id != ?1 AND g.trashed = 0
                UNION
                SELECT c.id, c.is_dir
                FROM sub s
                CROSS JOIN gd_nodes c
                WHERE s.is_dir = 1
                  AND c.drive_id = ?1
                  AND c.parent_id = s.id
                  AND c.id != ?1
                  AND c.trashed = 0
            )
            SELECT n.id, n.drive_id, n.parent_id, n.name, n.mime_type, n.is_dir, n.size,
                   n.md5_checksum, n.modified_time, n.shortcut_target_id, n.shortcut_target_mime, n.trashed
            FROM sub s
            CROSS JOIN gd_nodes n
            WHERE n.id = s.id",
        )?;
        let rows = stmt.query_map(params![drive_id, root_folder_id], map_cloud_node_row)?;
        let mut by_parent: HashMap<String, Vec<CloudNode>> = HashMap::new();
        for r in rows {
            let node = r?;
            by_parent
                .entry(node.parent_id.clone())
                .or_default()
                .push(node);
        }
        let mut out = Vec::new();
        let mut queue = VecDeque::new();
        let mut visited_dirs: HashSet<String> = HashSet::new();
        visited_dirs.insert(root_folder_id.to_string());
        queue.push_back((root_folder_id.to_string(), String::new()));
        while let Some((dir_id, prefix)) = queue.pop_front() {
            if let Some(children) = by_parent.remove(&dir_id) {
                for child in children {
                    let seg = Database::sanitize_drive_segment(&child.name);
                    let rel = if prefix.is_empty() {
                        seg
                    } else {
                        format!("{}/{}", prefix, seg)
                    };
                    if child.is_dir && visited_dirs.insert(child.id.clone()) {
                        queue.push_back((child.id.clone(), rel.clone()));
                    }
                    out.push((child, rel));
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::db::test_helpers::{sample_drive, sample_node};
    use crate::db::Database;
    use rusqlite::params;
    use tempfile::TempDir;

    #[test]
    fn list_subtree_files_with_rel_path_guards_empty_ids_and_corrupt_root_self_loop() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("traversal_harden.db")).expect("open db");
        let drive = sample_drive("drv_tr", "TravDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");
        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node("d_sub", "drv_tr", "drv_tr", "Sub", true),
                    sample_node("f_leaf", "drv_tr", "d_sub", "leaf.mkv", false),
                ],
            )
            .expect("replace drive tree");

        // Corrupt the drive root row so parent_id == drive_id (self-loop).
        {
            let conn = db.lock_writer_raw();
            conn.execute(
                "UPDATE gd_nodes SET parent_id = ?1 WHERE id = ?1",
                params!["drv_tr"],
            )
            .expect("corrupt root parent_id");
        }

        let read = db.blocking();
        assert!(read
            .list_subtree_files_with_rel_path("", "drv_tr")
            .expect("empty drive_id")
            .is_empty());
        assert!(read
            .list_subtree_files_with_rel_path("drv_tr", "")
            .expect("empty root_folder_id")
            .is_empty());

        let rows = read
            .list_subtree_files_with_rel_path("drv_tr", "drv_tr")
            .expect("subtree traversal with corrupt root");
        let ids: Vec<&str> = rows.iter().map(|(n, _)| n.id.as_str()).collect();
        assert!(!ids.contains(&"drv_tr"));
        assert!(ids.contains(&"d_sub"));
        assert!(ids.contains(&"f_leaf"));
    }
}
