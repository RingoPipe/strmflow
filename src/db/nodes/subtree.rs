use super::map_cloud_node_row;
use crate::db::{BlockingReadDb, BlockingWriteDb, Database};
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::collections::{HashMap, HashSet, VecDeque};

impl BlockingReadDb {
    pub fn count_subtree_files(&self, folder_id: &str) -> Result<usize> {
        let conn = self.read_conn();
        let file_count: i64 = conn.query_row(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT id, is_dir FROM gd_nodes WHERE id = ?1
                UNION ALL
                SELECT g.id, g.is_dir FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
             )
             SELECT COUNT(*) FROM sub WHERE is_dir = 0",
            params![folder_id],
            |r| r.get(0),
        )?;
        Ok(file_count as usize)
    }

    pub fn list_siblings_by_name(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND name = ?3 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id, parent_id, name], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn list_direct_children_alive(
        &self,
        drive_id: &str,
        parent_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id, parent_id], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    #[allow(dead_code)]
    pub fn find_surviving_sibling(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<Option<CloudNode>> {
        let conn = self.read_conn();
        conn.query_row(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2 AND name = ?3 AND id != ?4 AND trashed = 0
             LIMIT 1",
            params![drive_id, parent_id, name, excluded_id],
            map_cloud_node_row,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn list_subtree_files_with_rel_path(
        &self,
        drive_id: &str,
        root_folder_id: &str,
    ) -> Result<Vec<(CloudNode, String)>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "WITH RECURSIVE sub(id, drive_id, parent_id, name, mime_type, is_dir, size,
                               md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed) AS (
                SELECT g.id, g.drive_id, g.parent_id, g.name, g.mime_type, g.is_dir, g.size,
                       g.md5_checksum, g.modified_time, g.shortcut_target_id, g.shortcut_target_mime, g.trashed
                FROM gd_nodes g
                WHERE g.drive_id = ?1 AND g.parent_id = ?2 AND g.trashed = 0
                UNION ALL
                SELECT c.id, c.drive_id, c.parent_id, c.name, c.mime_type, c.is_dir, c.size,
                       c.md5_checksum, c.modified_time, c.shortcut_target_id, c.shortcut_target_mime, c.trashed
                FROM gd_nodes c
                JOIN sub s ON c.parent_id = s.id
                WHERE c.trashed = 0
            )
            SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                   md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
            FROM sub",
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

    pub fn find_folder_id_by_path(
        &self,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        let trimmed = cloud_path.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Ok(Some(drive_id.to_string()));
        }
        let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        let conn = self.read_conn();
        let Some(root_node) = Self::get_node_on_conn(&conn, drive_id)? else {
            return Ok(None);
        };
        let mut idx = 0;
        if !segments.is_empty() && segments[0] == root_node.name {
            idx = 1;
        }
        let mut cur_id = drive_id.to_string();
        for seg in &segments[idx..] {
            let next: Option<String> = conn
                .query_row(
                    "SELECT id FROM gd_nodes
                     WHERE drive_id = ?1 AND parent_id = ?2
                       AND (name = ?3 OR REPLACE(name, '/', '／') = ?3)
                       AND is_dir = 1 AND trashed = 0
                     LIMIT 1",
                    params![drive_id, cur_id, seg],
                    |r| r.get(0),
                )
                .optional()?;
            match next {
                Some(nid) => cur_id = nid,
                None => return Ok(None),
            }
        }
        Ok(Some(cur_id))
    }

    pub fn find_folder_ids_by_paths(
        &self,
        drive_id: &str,
        cloud_paths: &[String],
    ) -> Result<HashMap<String, Option<String>>> {
        let mut out: HashMap<String, Option<String>> = HashMap::with_capacity(cloud_paths.len());
        if cloud_paths.is_empty() {
            return Ok(out);
        }

        let mut non_empty_paths: Vec<&String> = Vec::with_capacity(cloud_paths.len());
        for cloud_path in cloud_paths {
            if out.contains_key(cloud_path) {
                continue;
            }
            if cloud_path.trim().trim_matches('/').is_empty() {
                out.insert(cloud_path.clone(), Some(drive_id.to_string()));
            } else {
                non_empty_paths.push(cloud_path);
            }
        }
        if non_empty_paths.is_empty() {
            return Ok(out);
        }

        let conn = self.read_conn();
        let Some(root_node) = Self::get_node_on_conn(&conn, drive_id)? else {
            for cloud_path in non_empty_paths {
                out.insert(cloud_path.clone(), None);
            }
            return Ok(out);
        };

        let mut stmt = conn.prepare(
            "SELECT id FROM gd_nodes
             WHERE drive_id = ?1 AND parent_id = ?2
               AND (name = ?3 OR REPLACE(name, '/', '／') = ?3)
               AND is_dir = 1 AND trashed = 0
             LIMIT 1",
        )?;
        let mut child_cache: HashMap<(String, String), Option<String>> = HashMap::new();

        for cloud_path in non_empty_paths {
            if out.contains_key(cloud_path) {
                continue;
            }
            let trimmed = cloud_path.trim().trim_matches('/');
            let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
            let idx = usize::from(!segments.is_empty() && segments[0] == root_node.name);
            let mut cur_id = drive_id.to_string();
            let mut found = true;
            for seg in &segments[idx..] {
                let key = (cur_id.clone(), (*seg).to_string());
                let next = if let Some(cached) = child_cache.get(&key) {
                    cached.clone()
                } else {
                    let queried: Option<String> = stmt
                        .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                        .optional()?;
                    child_cache.insert(key, queried.clone());
                    queried
                };
                match next {
                    Some(nid) => cur_id = nid,
                    None => {
                        found = false;
                        break;
                    }
                }
            }
            out.insert(cloud_path.clone(), if found { Some(cur_id) } else { None });
        }
        Ok(out)
    }

    pub fn browse_children(&self, drive_id: &str, parent_id: &str) -> Result<Vec<CloudNode>> {
        let pid = if parent_id.is_empty() {
            drive_id
        } else {
            parent_id
        };
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes INDEXED BY idx_nodes_drive_parent_dir_name
             WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0
             ORDER BY is_dir DESC, name ASC
             LIMIT 1000",
        )?;
        let rows = stmt.query_map(params![drive_id, pid], map_cloud_node_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    /// Reconciles live API direct children of a single folder into SQLite `gd_nodes`.
    /// Upserts all returned children and removes direct children that no longer exist in this folder.
    pub fn replace_folder_direct_children(
        &self,
        drive_id: &str,
        parent_id: &str,
        live_children: &[CloudNode],
    ) -> Result<()> {
        let pid = if parent_id.is_empty() {
            drive_id
        } else {
            parent_id
        };
        let live_ids: HashSet<&str> = live_children.iter().map(|n| n.id.as_str()).collect();
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;

        let existing_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id
                 FROM gd_nodes
                 WHERE drive_id = ?1 AND parent_id = ?2 AND id != ?1 AND trashed = 0",
            )?;
            let rows = stmt.query_map(params![drive_id, pid], |r| r.get::<_, String>(0))?;
            let mut ids = Vec::new();
            for r in rows {
                ids.push(r?);
            }
            ids
        };

        for old_id in &existing_ids {
            if !live_ids.contains(old_id.as_str()) {
                tx.execute(
                    "DELETE FROM gd_nodes WHERE drive_id = ?1 AND id = ?2 AND parent_id = ?3",
                    params![drive_id, old_id, pid],
                )?;
            }
        }
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO gd_nodes
                 (id, drive_id, parent_id, name, mime_type, is_dir, size, md5_checksum,
                  modified_time, shortcut_target_id, shortcut_target_mime, trashed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                   drive_id=excluded.drive_id,
                   parent_id=excluded.parent_id,
                   name=excluded.name,
                   mime_type=excluded.mime_type,
                   is_dir=excluded.is_dir,
                   size=excluded.size,
                   md5_checksum=excluded.md5_checksum,
                   modified_time=excluded.modified_time,
                   shortcut_target_id=excluded.shortcut_target_id,
                   shortcut_target_mime=excluded.shortcut_target_mime,
                   trashed=excluded.trashed",
            )?;
            for n in live_children {
                stmt.execute(params![
                    n.id,
                    drive_id,
                    pid,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1i64 } else { 0i64 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1i64 } else { 0i64 },
                ])?;
            }
        }
        tx.commit()?;
        drop(conn);
        let _ = self.refresh_drive_node_count(drive_id);
        Ok(())
    }
}
