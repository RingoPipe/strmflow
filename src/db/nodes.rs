use super::{BlockingReadDb, BlockingWriteDb, Database, SQLITE_IN_CHUNK_SIZE};
use crate::models::*;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::collections::{HashMap, HashSet};

pub(super) type AncestorRow = (String, String, String, String, bool);

impl BlockingReadDb {
    pub fn get_node(&self, id: &str) -> Result<Option<CloudNode>> {
        let conn = self.read_conn();
        Self::get_node_on_conn(&conn, id)
    }

    fn get_node_on_conn(conn: &Connection, id: &str) -> Result<Option<CloudNode>> {
        conn.query_row(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes WHERE id = ?1",
            params![id],
            |r| {
                Ok(CloudNode {
                    id: r.get(0)?,
                    drive_id: r.get(1)?,
                    parent_id: r.get(2)?,
                    name: r.get(3)?,
                    mime_type: r.get(4)?,
                    is_dir: r.get::<_, i64>(5)? != 0,
                    size: r.get(6)?,
                    md5_checksum: r.get(7)?,
                    modified_time: r.get(8)?,
                    shortcut_target_id: r.get(9)?,
                    shortcut_target_mime: r.get(10)?,
                    trashed: r.get::<_, i64>(11)? != 0,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn resolve_node_path(&self, id: &str) -> Result<Option<String>> {
        let conn = self.read_conn();
        Self::resolve_node_path_on_conn(&conn, id)
    }

    pub(super) fn resolve_node_path_on_conn(conn: &Connection, id: &str) -> Result<Option<String>> {
        let mut parts = Vec::new();
        let mut cur = id.to_string();
        let mut visited = HashSet::new();
        while !cur.is_empty() {
            if !visited.insert(cur.clone()) {
                return Ok(None);
            }
            let Some(node) = Self::get_node_on_conn(conn, &cur)? else {
                return Ok(None);
            };
            if node.trashed {
                return Ok(None);
            }
            parts.push(Database::sanitize_drive_segment(&node.name));
            if node.parent_id.is_empty() || node.id == node.drive_id {
                parts.reverse();
                return Ok(Some(format!("/{}", parts.join("/"))));
            }
            cur = node.parent_id;
        }
        Ok(None)
    }

    pub(super) fn resolve_ancestor_path_cached<F>(
        start_id: &str,
        cache: &mut HashMap<String, Option<String>>,
        fetch_node: &mut F,
    ) -> Result<Option<String>>
    where
        F: FnMut(&str) -> Result<Option<(String, String, String, String, bool)>>,
    {
        if start_id.is_empty() {
            return Ok(None);
        }
        if let Some(cached) = cache.get(start_id) {
            return Ok(cached.clone());
        }

        let mut chain: Vec<(String, String)> = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut cur = start_id.to_string();

        let base_path: Option<String> = loop {
            if let Some(cached) = cache.get(&cur) {
                break cached.clone();
            }
            if !visited.insert(cur.clone()) {
                break None;
            }
            let Some((id, drive_id, parent_id, name, trashed)) = fetch_node(&cur)? else {
                cache.insert(cur, None);
                break None;
            };
            if trashed {
                cache.insert(id, None);
                break None;
            }
            let seg = Database::sanitize_drive_segment(&name);
            if parent_id.is_empty() || id == drive_id {
                let root_path = format!("/{}", seg);
                cache.insert(id, Some(root_path.clone()));
                break Some(root_path);
            }
            chain.push((id, seg));
            cur = parent_id;
        };

        match base_path {
            Some(mut acc) => {
                for (nid, seg) in chain.into_iter().rev() {
                    acc = format!("{}/{}", acc, seg);
                    cache.insert(nid, Some(acc.clone()));
                }
                Ok(Some(acc))
            }
            None => {
                for (nid, _) in chain {
                    cache.insert(nid, None);
                }
                Ok(None)
            }
        }
    }

    pub(super) fn resolve_matched_node_path_cached<F>(
        n: &CloudNode,
        cache: &mut HashMap<String, Option<String>>,
        fetch_node: &mut F,
    ) -> Result<String>
    where
        F: FnMut(&str) -> Result<Option<(String, String, String, String, bool)>>,
    {
        if n.trashed {
            return Ok(format!("/{}", n.name));
        }
        let seg = Database::sanitize_drive_segment(&n.name);
        let resolved = if n.parent_id.is_empty() || n.id == n.drive_id {
            Some(format!("/{}", seg))
        } else if n.parent_id == n.id {
            None
        } else {
            Self::resolve_ancestor_path_cached(&n.parent_id, cache, fetch_node)?
                .map(|parent_path| format!("{}/{}", parent_path, seg))
        };
        cache.insert(n.id.clone(), resolved.clone());
        Ok(resolved.unwrap_or_else(|| format!("/{}", n.name)))
    }

    pub(super) fn resolve_nodes_paths_on_conn(
        conn: &Connection,
        nodes: &[CloudNode],
    ) -> Result<Vec<String>> {
        let mut cache: HashMap<String, Option<String>> = HashMap::new();
        let mut stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
        )?;
        let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
            stmt.query_row(params![id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                ))
            })
            .optional()
            .map_err(Into::into)
        };

        let mut paths = Vec::with_capacity(nodes.len());
        for n in nodes {
            paths.push(Self::resolve_matched_node_path_cached(
                n,
                &mut cache,
                &mut fetch_node,
            )?);
        }
        Ok(paths)
    }

    /// Batch-loads nodes and resolves their full paths on a single read connection.
    ///
    /// - Chunks `IN (...)` queries to at most `SQLITE_IN_CHUNK_SIZE` (500) IDs.
    /// - Reuses `resolve_ancestor_path_cached` so shared ancestor chains are walked once.
    /// - Matches exact `(get_node(id), resolve_node_path(id))` semantics (including `trashed` nodes
    ///   returning `(node, None)`).
    pub fn get_nodes_with_paths_batch(
        &self,
        file_ids: &[&str],
    ) -> Result<HashMap<String, (CloudNode, Option<String>)>> {
        let mut unique_ids: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for &id in file_ids {
            if !id.is_empty() && seen.insert(id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let conn = self.read_conn();
        let mut nodes_by_id: HashMap<String, CloudNode> = HashMap::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE id IN ({})",
                placeholders
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter().copied()), |r| {
                Ok(CloudNode {
                    id: r.get(0)?,
                    drive_id: r.get(1)?,
                    parent_id: r.get(2)?,
                    name: r.get(3)?,
                    mime_type: r.get(4)?,
                    is_dir: r.get::<_, i64>(5)? != 0,
                    size: r.get(6)?,
                    md5_checksum: r.get(7)?,
                    modified_time: r.get(8)?,
                    shortcut_target_id: r.get(9)?,
                    shortcut_target_mime: r.get(10)?,
                    trashed: r.get::<_, i64>(11)? != 0,
                })
            })?;
            for row in rows {
                let node = row?;
                nodes_by_id.insert(node.id.clone(), node);
            }
        }

        if nodes_by_id.is_empty() {
            return Ok(HashMap::new());
        }

        let mut path_cache: HashMap<String, Option<String>> =
            HashMap::with_capacity(nodes_by_id.len());
        let mut anc_stmt = conn.prepare_cached(
            "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
        )?;
        let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
            if let Some(n) = nodes_by_id.get(id) {
                return Ok(Some((
                    n.id.clone(),
                    n.drive_id.clone(),
                    n.parent_id.clone(),
                    n.name.clone(),
                    n.trashed,
                )));
            }
            anc_stmt
                .query_row(params![id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)? != 0,
                    ))
                })
                .optional()
                .map_err(Into::into)
        };

        let mut resolved_paths: HashMap<String, Option<String>> =
            HashMap::with_capacity(nodes_by_id.len());
        for (id, n) in &nodes_by_id {
            let path = if n.trashed {
                path_cache.insert(id.clone(), None);
                None
            } else {
                let seg = Database::sanitize_drive_segment(&n.name);
                let resolved = if n.parent_id.is_empty() || n.id == n.drive_id {
                    Some(format!("/{}", seg))
                } else if n.parent_id == n.id {
                    None
                } else {
                    Self::resolve_ancestor_path_cached(
                        &n.parent_id,
                        &mut path_cache,
                        &mut fetch_node,
                    )?
                    .map(|parent_path| format!("{}/{}", parent_path, seg))
                };
                path_cache.insert(id.clone(), resolved.clone());
                resolved
            };
            resolved_paths.insert(id.clone(), path);
        }

        let mut out = HashMap::with_capacity(nodes_by_id.len());
        for (id, node) in nodes_by_id {
            let path = resolved_paths.remove(&id).flatten();
            out.insert(id, (node, path));
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn upsert_node(&self, n: &CloudNode) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO gd_nodes (
                id, drive_id, parent_id, name, mime_type, is_dir, size,
                md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                n.id,
                n.drive_id,
                n.parent_id,
                n.name,
                n.mime_type,
                if n.is_dir { 1 } else { 0 },
                n.size,
                n.md5_checksum,
                n.modified_time,
                n.shortcut_target_id,
                n.shortcut_target_mime,
                if n.trashed { 1 } else { 0 },
            ],
        )?;
        Ok(())
    }

    pub fn delete_node_subtree(&self, folder_id: &str) -> Result<usize> {
        let conn = self.lock_writer();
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
        conn.execute(
            "WITH RECURSIVE sub(id) AS (
                SELECT id FROM gd_nodes WHERE id = ?1
                UNION ALL
                SELECT g.id FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
             )
             DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)",
            params![folder_id],
        )?;
        Ok(file_count as usize)
    }

    pub fn delete_single_node(&self, file_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute("DELETE FROM gd_nodes WHERE id = ?1", params![file_id])?;
        Ok(())
    }

    pub fn update_node_parent(&self, file_id: &str, new_parent_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1",
            params![file_id, new_parent_id],
        )?;
        Ok(())
    }

    pub fn update_node_name(&self, file_id: &str, new_name: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE gd_nodes SET name = ?2 WHERE id = ?1",
            params![file_id, new_name],
        )?;
        Ok(())
    }

    pub fn refresh_drive_node_count(&self, drive_id: &str) -> Result<()> {
        let conn = self.lock_writer();
        let alive_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1",
            params![drive_id, alive_count],
        )?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn list_all_drive_nodes(&self, drive_id: &str) -> Result<Vec<CloudNode>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1 AND trashed = 0",
        )?;
        let rows = stmt.query_map(params![drive_id], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn refresh_drive_stats_and_token(&self, drive_id: &str, new_token: &str) -> Result<()> {
        let conn = self.lock_writer();
        let alive_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
             WHERE drive_id = ?1",
            params![drive_id, new_token, alive_count, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Atomically applies all staged incremental node mutations (upserts, subtree deletes,
    /// single-node deletes) and optionally advances `start_page_token` inside ONE SQLite
    /// transaction. Eliminates both per-row implicit commit IO amplification and half-applied
    /// state on crash/task failure.
    pub fn commit_incremental_batch(
        &self,
        drive_id: &str,
        upserts: &[CloudNode],
        deleted_dir_ids: &[String],
        deleted_file_ids: &[String],
        new_token: Option<&str>,
    ) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction()?;

        if !upserts.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO gd_nodes (
                    id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for n in upserts {
                stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }

        for folder_id in deleted_dir_ids {
            tx.execute(
                "WITH RECURSIVE sub(id) AS (
                    SELECT id FROM gd_nodes WHERE id = ?1
                    UNION ALL
                    SELECT g.id FROM gd_nodes g JOIN sub s ON g.parent_id = s.id
                 )
                 DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)",
                params![folder_id],
            )?;
        }

        if !deleted_file_ids.is_empty() {
            let mut del_stmt = tx.prepare_cached("DELETE FROM gd_nodes WHERE id = ?1")?;
            for fid in deleted_file_ids {
                del_stmt.execute(params![fid])?;
            }
        }

        let alive_count: i64 = tx.query_row(
            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
            params![drive_id],
            |r| r.get(0),
        )?;
        if let Some(tok) = new_token {
            tx.execute(
                "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_inc_sync_at = ?4
                 WHERE drive_id = ?1",
                params![drive_id, tok, alive_count, Utc::now().to_rfc3339()],
            )?;
        } else {
            tx.execute(
                "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1",
                params![drive_id, alive_count],
            )?;
        }

        tx.commit()?;
        Ok(())
    }
}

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
        let rows = stmt.query_map(params![drive_id, parent_id, name], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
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
        let rows = stmt.query_map(params![drive_id, parent_id], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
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
            |r| {
                Ok(CloudNode {
                    id: r.get(0)?,
                    drive_id: r.get(1)?,
                    parent_id: r.get(2)?,
                    name: r.get(3)?,
                    mime_type: r.get(4)?,
                    is_dir: r.get::<_, i64>(5)? != 0,
                    size: r.get(6)?,
                    md5_checksum: r.get(7)?,
                    modified_time: r.get(8)?,
                    shortcut_target_id: r.get(9)?,
                    shortcut_target_mime: r.get(10)?,
                    trashed: r.get::<_, i64>(11)? != 0,
                })
            },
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
        let rows = stmt.query_map(params![drive_id, root_folder_id], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
        let mut by_parent: std::collections::HashMap<String, Vec<CloudNode>> =
            std::collections::HashMap::new();
        for r in rows {
            let node = r?;
            by_parent
                .entry(node.parent_id.clone())
                .or_default()
                .push(node);
        }
        let mut out = Vec::new();
        let mut queue = std::collections::VecDeque::new();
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
        let rows = stmt.query_map(params![drive_id, pid], |r| {
            Ok(CloudNode {
                id: r.get(0)?,
                drive_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                mime_type: r.get(4)?,
                is_dir: r.get::<_, i64>(5)? != 0,
                size: r.get(6)?,
                md5_checksum: r.get(7)?,
                modified_time: r.get(8)?,
                shortcut_target_id: r.get(9)?,
                shortcut_target_mime: r.get(10)?,
                trashed: r.get::<_, i64>(11)? != 0,
            })
        })?;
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

impl BlockingWriteDb {
    pub fn record_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO self_uploads (file_id, md5_checksum, uploaded_at)
             VALUES (?1, ?2, ?3)",
            params![file_id, md5_checksum, Utc::now().timestamp()],
        )?;
        Ok(())
    }

    pub fn record_self_uploads_and_upsert_nodes(&self, nodes: &[CloudNode]) -> Result<()> {
        if nodes.is_empty() {
            return Ok(());
        }
        let uploaded_at = Utc::now().timestamp();
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut self_up_stmt = tx.prepare(
                "INSERT OR REPLACE INTO self_uploads (file_id, md5_checksum, uploaded_at)
                 VALUES (?1, ?2, ?3)",
            )?;
            let mut upsert_stmt = tx.prepare(
                "INSERT OR REPLACE INTO gd_nodes (
                    id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for n in nodes {
                self_up_stmt.execute(params![n.id, n.md5_checksum, uploaded_at])?;
                upsert_stmt.execute(params![
                    n.id,
                    n.drive_id,
                    n.parent_id,
                    n.name,
                    n.mime_type,
                    if n.is_dir { 1 } else { 0 },
                    n.size,
                    n.md5_checksum,
                    n.modified_time,
                    n.shortcut_target_id,
                    n.shortcut_target_mime,
                    if n.trashed { 1 } else { 0 },
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

impl BlockingReadDb {
    pub fn is_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<bool> {
        let conn = self.read_conn();
        let stored: Option<String> = conn
            .query_row(
                "SELECT md5_checksum FROM self_uploads WHERE file_id = ?1",
                params![file_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(stored
            .map(|m| m == md5_checksum || md5_checksum.is_empty())
            .unwrap_or(false))
    }

    /// Batch-loads stored MD5 checksums from `self_uploads` for the given `file_ids`
    /// using chunked `IN (...)` queries (`<= 500` IDs per query).
    pub fn get_self_upload_md5s_batch(&self, file_ids: &[&str]) -> Result<HashMap<String, String>> {
        let mut unique_ids: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for &id in file_ids {
            if !id.is_empty() && seen.insert(id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let conn = self.read_conn();
        let mut out = HashMap::new();
        for chunk in unique_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT file_id, md5_checksum FROM self_uploads WHERE file_id IN ({})",
                placeholders
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter().copied()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (fid, md5) = row?;
                out.insert(fid, md5);
            }
        }
        Ok(out)
    }

    pub fn is_self_upload_match(
        stored_md5s: &HashMap<String, String>,
        file_id: &str,
        md5_checksum: &str,
    ) -> bool {
        stored_md5s
            .get(file_id)
            .map(|m| m == md5_checksum || md5_checksum.is_empty())
            .unwrap_or(false)
    }
}

#[allow(dead_code)]
impl Database {
    pub async fn get_node(&self, id: &str) -> Result<Option<CloudNode>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_node(&id)).await
    }

    pub async fn resolve_node_path(&self, id: &str) -> Result<Option<String>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.resolve_node_path(&id)).await
    }

    pub async fn upsert_node(&self, n: &CloudNode) -> Result<()> {
        let n = n.clone();
        self.run_blocking_write(move |db| db.upsert_node(&n)).await
    }

    pub async fn delete_node_subtree(&self, folder_id: &str) -> Result<usize> {
        let folder_id = folder_id.to_string();
        self.run_blocking_write(move |db| db.delete_node_subtree(&folder_id))
            .await
    }

    pub async fn delete_single_node(&self, file_id: &str) -> Result<()> {
        let file_id = file_id.to_string();
        self.run_blocking_write(move |db| db.delete_single_node(&file_id))
            .await
    }

    pub async fn update_node_parent(&self, file_id: &str, new_parent_id: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let new_parent_id = new_parent_id.to_string();
        self.run_blocking_write(move |db| db.update_node_parent(&file_id, &new_parent_id))
            .await
    }

    pub async fn update_node_name(&self, file_id: &str, new_name: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let new_name = new_name.to_string();
        self.run_blocking_write(move |db| db.update_node_name(&file_id, &new_name))
            .await
    }

    pub async fn refresh_drive_node_count(&self, drive_id: &str) -> Result<()> {
        let drive_id = drive_id.to_string();
        self.run_blocking_write(move |db| db.refresh_drive_node_count(&drive_id))
            .await
    }

    pub async fn list_all_drive_nodes(&self, drive_id: &str) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        self.run_blocking(move |db| db.list_all_drive_nodes(&drive_id))
            .await
    }

    pub async fn refresh_drive_stats_and_token(
        &self,
        drive_id: &str,
        new_token: &str,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let new_token = new_token.to_string();
        self.run_blocking_write(move |db| db.refresh_drive_stats_and_token(&drive_id, &new_token))
            .await
    }

    #[allow(dead_code)]
    pub async fn commit_incremental_batch(
        &self,
        drive_id: &str,
        upserts: &[CloudNode],
        deleted_dir_ids: &[String],
        deleted_file_ids: &[String],
        new_token: Option<&str>,
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let upserts = upserts.to_vec();
        let deleted_dir_ids = deleted_dir_ids.to_vec();
        let deleted_file_ids = deleted_file_ids.to_vec();
        let new_token = new_token.map(str::to_string);
        self.run_blocking_write(move |db| {
            db.commit_incremental_batch(
                &drive_id,
                &upserts,
                &deleted_dir_ids,
                &deleted_file_ids,
                new_token.as_deref(),
            )
        })
        .await
    }

    pub async fn count_subtree_files(&self, folder_id: &str) -> Result<usize> {
        let folder_id = folder_id.to_string();
        self.run_blocking(move |db| db.count_subtree_files(&folder_id))
            .await
    }

    #[allow(dead_code)]
    pub async fn list_siblings_by_name(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
    ) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let name = name.to_string();
        self.run_blocking(move |db| db.list_siblings_by_name(&drive_id, &parent_id, &name))
            .await
    }

    #[allow(dead_code)]
    pub async fn list_direct_children_alive(
        &self,
        drive_id: &str,
        parent_id: &str,
    ) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        self.run_blocking(move |db| db.list_direct_children_alive(&drive_id, &parent_id))
            .await
    }

    #[allow(dead_code)]
    pub async fn find_surviving_sibling(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<Option<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let name = name.to_string();
        let excluded_id = excluded_id.to_string();
        self.run_blocking(move |db| {
            db.find_surviving_sibling(&drive_id, &parent_id, &name, &excluded_id)
        })
        .await
    }

    pub async fn list_subtree_files_with_rel_path(
        &self,
        drive_id: &str,
        root_folder_id: &str,
    ) -> Result<Vec<(CloudNode, String)>> {
        let drive_id = drive_id.to_string();
        let root_folder_id = root_folder_id.to_string();
        self.run_blocking(move |db| db.list_subtree_files_with_rel_path(&drive_id, &root_folder_id))
            .await
    }

    pub async fn find_folder_id_by_path(
        &self,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        let drive_id = drive_id.to_string();
        let cloud_path = cloud_path.to_string();
        self.run_blocking(move |db| db.find_folder_id_by_path(&drive_id, &cloud_path))
            .await
    }

    pub async fn browse_children(&self, drive_id: &str, parent_id: &str) -> Result<Vec<CloudNode>> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        self.run_blocking(move |db| db.browse_children(&drive_id, &parent_id))
            .await
    }

    pub async fn replace_folder_direct_children(
        &self,
        drive_id: &str,
        parent_id: &str,
        live_children: &[CloudNode],
    ) -> Result<()> {
        let drive_id = drive_id.to_string();
        let parent_id = parent_id.to_string();
        let live_children = live_children.to_vec();
        self.run_blocking_write(move |db| {
            db.replace_folder_direct_children(&drive_id, &parent_id, &live_children)
        })
        .await
    }

    pub async fn record_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<()> {
        let file_id = file_id.to_string();
        let md5_checksum = md5_checksum.to_string();
        self.run_blocking_write(move |db| db.record_self_upload(&file_id, &md5_checksum))
            .await
    }

    pub async fn is_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<bool> {
        let file_id = file_id.to_string();
        let md5_checksum = md5_checksum.to_string();
        self.run_blocking(move |db| db.is_self_upload(&file_id, &md5_checksum))
            .await
    }
}
