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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::*;
    use crate::db::READER_POOL_SIZE;
    use std::sync::Arc;
    use tempfile::TempDir;

    #[test]
    fn test_list_subtree_files_with_rel_path_sanitizes_traversal_segments() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("subtree_sanitize.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv_sec", "SecDrive");
        db.upsert_drive(&drive).unwrap();

        let nodes = vec![
            CloudNode {
                id: "node-bs".into(),
                drive_id: "drv_sec".into(),
                parent_id: "drv_sec".into(),
                name: r"..\canary_escape_bs.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir-dd".into(),
                drive_id: "drv_sec".into(),
                parent_id: "drv_sec".into(),
                name: "..".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "node-dd".into(),
                drive_id: "drv_sec".into(),
                parent_id: "dir-dd".into(),
                name: "canary_escape_dd.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir-dot".into(),
                drive_id: "drv_sec".into(),
                parent_id: "drv_sec".into(),
                name: ".".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "node-dot".into(),
                drive_id: "drv_sec".into(),
                parent_id: "dir-dot".into(),
                name: "dot_child.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1024,
                md5_checksum: String::new(),
                modified_time: 1,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.replace_drive_tree(&drive, &nodes).unwrap();

        let sub = db
            .list_subtree_files_with_rel_path("drv_sec", "drv_sec")
            .unwrap();
        let find_rel = |id: &str| {
            sub.iter()
                .find(|(n, _)| n.id == id)
                .map(|(_, rel)| rel.clone())
                .unwrap()
        };
        assert_eq!(find_rel("node-bs"), "..\u{FF3C}canary_escape_bs.mkv");
        assert_eq!(find_rel("node-dd"), "\u{FF0E}\u{FF0E}/canary_escape_dd.mkv");
        assert_eq!(find_rel("node-dot"), "\u{FF0E}/dot_child.mkv");
    }

    #[test]
    fn test_batch_path_resolver_caches_shared_ancestors_under_single_lock() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("ancestor_cache.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv1", "MediaRoot");
        db.upsert_drive(&drive).unwrap();

        let mut nodes = vec![
            sample_node("d_lib", "drv1", "drv1", "Library", true),
            sample_node("d_show", "drv1", "d_lib", "MyShow", true),
            sample_node("d_s1", "drv1", "d_show", "Season 1", true),
            sample_node("d_s2", "drv1", "d_show", "Season 2", true),
        ];
        for i in 0..20 {
            nodes.push(sample_node(
                &format!("s1_ep_{:02}", i),
                "drv1",
                "d_s1",
                &format!("Episode {:02}.mkv", i),
                false,
            ));
        }
        for i in 0..10 {
            nodes.push(sample_node(
                &format!("s2_ep_{:02}", i),
                "drv1",
                "d_s2",
                &format!("Episode {:02}.mkv", i + 20),
                false,
            ));
        }
        db.replace_drive_tree(&drive, &nodes).unwrap();

        // Verify each shared ancestor is queried at most once across 30 matched siblings.
        let matched: Vec<CloudNode> = nodes.iter().filter(|n| !n.is_dir).cloned().collect();
        let mut fetch_counts: HashMap<String, usize> = HashMap::new();
        {
            let conn = db.read_conn();
            let mut stmt = conn
                .prepare_cached(
                    "SELECT id, drive_id, parent_id, name, trashed FROM gd_nodes WHERE id = ?1",
                )
                .unwrap();
            let mut cache: HashMap<String, Option<String>> = HashMap::new();
            let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
                *fetch_counts.entry(id.to_string()).or_insert(0) += 1;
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

            let mut resolved = Vec::new();
            for n in &matched {
                resolved.push(
                    BlockingReadDb::resolve_matched_node_path_cached(
                        n,
                        &mut cache,
                        &mut fetch_node,
                    )
                    .unwrap(),
                );
            }
            assert_eq!(resolved.len(), 30);
            assert_eq!(
                resolved[0],
                "/MediaRoot/Library/MyShow/Season 1/Episode 00.mkv"
            );
            assert_eq!(
                resolved[20],
                "/MediaRoot/Library/MyShow/Season 2/Episode 20.mkv"
            );
        }

        // Every shared ancestor directory must be fetched at most once.
        for ancestor_id in ["d_s1", "d_s2", "d_show", "d_lib", "drv1"] {
            assert_eq!(
                fetch_counts.get(ancestor_id).copied().unwrap_or(0),
                1,
                "ancestor {} should be fetched exactly once",
                ancestor_id
            );
        }
        // Matched leaf files themselves must not be re-fetched from SQLite at all.
        assert_eq!(fetch_counts.len(), 5);

        // Verify search_drive_nodes holds at most ONE reader connection from the pool:
        // hold READER_POOL_SIZE - 1 connections so only 1 remains; nested acquire would deadlock.
        let _held_readers: Vec<_> = (0..(READER_POOL_SIZE - 1))
            .map(|_| db.read_conn())
            .collect();
        let results = db.search_drive_nodes("drv1", "Episode", "all", 50).unwrap();
        assert_eq!(results.len(), 30);
        assert_eq!(
            results[0].1,
            "/MediaRoot/Library/MyShow/Season 1/Episode 00.mkv"
        );
    }

    #[test]
    fn test_replace_folder_direct_children_concurrent_atomicity() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("replace_children_conc.db"))
            .unwrap()
            .blocking();
        let drive = sample_drive("drv_rep", "ReplaceDrive");
        db.upsert_drive(&drive).unwrap();
        db.replace_drive_tree(
            &drive,
            &[sample_node("dir_p", "drv_rep", "drv_rep", "Folder", true)],
        )
        .unwrap();

        let worker_count = 6usize;
        let sets: Vec<Vec<CloudNode>> = (0..worker_count)
            .map(|w| {
                (0..8usize)
                    .map(|j| {
                        sample_node(
                            &format!("set{}_child{}", w, j),
                            "drv_rep",
                            "dir_p",
                            &format!("S{}_File{}.mkv", w, j),
                            false,
                        )
                    })
                    .collect()
            })
            .collect();

        let valid_id_sets: Vec<HashSet<String>> = sets
            .iter()
            .map(|s| s.iter().map(|n| n.id.clone()).collect())
            .collect();

        for _round in 0..8 {
            let barrier = Arc::new(std::sync::Barrier::new(worker_count));
            let mut handles = Vec::with_capacity(worker_count);
            for children_set in sets.iter().take(worker_count) {
                let db_w = db.clone();
                let bar = barrier.clone();
                let children = children_set.clone();
                handles.push(std::thread::spawn(move || {
                    bar.wait();
                    db_w.replace_folder_direct_children("drv_rep", "dir_p", &children)
                        .unwrap();
                }));
            }
            for h in handles {
                h.join().unwrap();
            }

            let actual: HashSet<String> = db
                .browse_children("drv_rep", "dir_p")
                .unwrap()
                .into_iter()
                .map(|n| n.id)
                .collect();
            assert!(
                valid_id_sets.iter().any(|expected| expected == &actual),
                "concurrent replace_folder_direct_children must leave one complete child set without stale or missing rows; got {:?}",
                actual
            );
        }
    }

    #[tokio::test]
    async fn test_record_self_uploads_and_upsert_nodes_atomic_batch() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("batch_upload.db")).unwrap();
        let drive = sample_drive("drv_up", "UploadDrive");
        db.upsert_drive(&drive).await.unwrap();

        let n1 = CloudNode {
            md5_checksum: "md5_1".to_string(),
            ..sample_node("meta_1", "drv_up", "drv_up", "a.nfo", false)
        };
        let n2 = CloudNode {
            md5_checksum: "md5_2".to_string(),
            ..sample_node("meta_2", "drv_up", "drv_up", "b.nfo", false)
        };
        let nodes = vec![n1.clone(), n2.clone()];

        db.run_blocking_write(move |bdb| bdb.record_self_uploads_and_upsert_nodes(&nodes))
            .await
            .unwrap();

        let (got1, got2, self1, self2) = db
            .run_blocking(|bdb| {
                Ok((
                    bdb.get_node("meta_1")?,
                    bdb.get_node("meta_2")?,
                    bdb.is_self_upload("meta_1", "md5_1")?,
                    bdb.is_self_upload("meta_2", "md5_2")?,
                ))
            })
            .await
            .unwrap();
        assert!(got1.is_some());
        assert!(got2.is_some());
        assert!(self1);
        assert!(self2);

        // Inject a SQLite trigger failure on the 2nd node in a batch and verify full rollback.
        {
            let conn = db.lock_writer_raw();
            conn.execute_batch(
                "CREATE TRIGGER fail_meta_bad BEFORE INSERT ON gd_nodes
                 WHEN NEW.id = 'meta_bad'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected_node_fail');
                 END;",
            )
            .unwrap();
        }
        let n3 = CloudNode {
            md5_checksum: "md5_3".to_string(),
            ..sample_node("meta_3", "drv_up", "drv_up", "c.nfo", false)
        };
        let n_bad = CloudNode {
            md5_checksum: "md5_bad".to_string(),
            ..sample_node("meta_bad", "drv_up", "drv_up", "bad.nfo", false)
        };
        let failing_batch = vec![n3, n_bad];
        let err = db
            .run_blocking_write(move |bdb| bdb.record_self_uploads_and_upsert_nodes(&failing_batch))
            .await
            .expect_err("trigger failure must abort batch transaction");
        assert!(err.to_string().contains("injected_node_fail"));

        let (got3, self3) = db
            .run_blocking(|bdb| {
                Ok((
                    bdb.get_node("meta_3")?,
                    bdb.is_self_upload("meta_3", "md5_3")?,
                ))
            })
            .await
            .unwrap();
        assert!(
            got3.is_none(),
            "rolled-back node must not persist in gd_nodes"
        );
        assert!(!self3, "rolled-back self_upload must not persist");
    }

    #[test]
    fn test_batched_self_uploads_and_nodes_with_paths_over_500_chunking() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("batch_lookup.db")).unwrap();
        let bdb = db.blocking();

        // Empty input handling
        assert!(bdb.get_self_upload_md5s_batch(&[]).unwrap().is_empty());
        assert!(bdb.get_nodes_with_paths_batch(&[]).unwrap().is_empty());

        let drive = sample_drive("drv_batch", "BatchDrive");
        bdb.upsert_drive(&drive).unwrap();

        let mut nodes = vec![
            sample_node("dir_movies", "drv_batch", "drv_batch", "Movies", true),
            sample_node("dir_sub", "drv_batch", "dir_movies", "2026", true),
        ];
        // Insert 620 alive files (> 500 chunk boundary) + 1 trashed file + 1 orphan file
        let mut query_ids: Vec<String> = Vec::new();
        for i in 0..620usize {
            let id = format!("file_{:04}", i);
            let mut n = sample_node(
                &id,
                "drv_batch",
                "dir_sub",
                &format!("ep_{:04}.mkv", i),
                false,
            );
            n.md5_checksum = format!("md5_{:04}", i);
            nodes.push(n);
            query_ids.push(id.clone());
            if i % 2 == 0 {
                bdb.record_self_upload(&id, &format!("md5_{:04}", i))
                    .unwrap();
            }
        }
        let mut trashed_node =
            sample_node("file_trashed", "drv_batch", "dir_sub", "old.mkv", false);
        trashed_node.trashed = true;
        nodes.push(trashed_node);
        nodes.push(sample_node(
            "file_orphan",
            "drv_batch",
            "missing_parent",
            "orphan.mkv",
            false,
        ));
        bdb.replace_drive_tree(&drive, &nodes).unwrap();

        // Include duplicates, root, trashed, orphan, and non-existent IDs
        query_ids.push("file_0000".into());
        query_ids.push("file_0619".into());
        query_ids.push("drv_batch".into());
        query_ids.push("file_trashed".into());
        query_ids.push("file_orphan".into());
        query_ids.push("does_not_exist".into());
        let id_refs: Vec<&str> = query_ids.iter().map(|s| s.as_str()).collect();

        // 1. Batched self_uploads parity
        let stored_md5s = bdb.get_self_upload_md5s_batch(&id_refs).unwrap();
        assert_eq!(stored_md5s.len(), 310);
        assert!(BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0000",
            "md5_0000"
        ));
        assert!(BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0000",
            ""
        ));
        assert!(!BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0000",
            "wrong_md5"
        ));
        assert!(!BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0001",
            "md5_0001"
        ));
        assert!(BlockingReadDb::is_self_upload_match(
            &stored_md5s,
            "file_0618",
            "md5_0618"
        ));

        // 2. Batched get_nodes_with_paths parity
        let snapshots = bdb.get_nodes_with_paths_batch(&id_refs).unwrap();
        assert_eq!(snapshots.len(), 623); // 620 alive + root + trashed + orphan
        assert!(!snapshots.contains_key("does_not_exist"));

        let (n0, p0) = snapshots.get("file_0000").unwrap();
        assert_eq!(n0.name, "ep_0000.mkv");
        assert_eq!(p0.as_deref(), Some("/BatchDrive/Movies/2026/ep_0000.mkv"));

        let (n619, p619) = snapshots.get("file_0619").unwrap();
        assert_eq!(n619.name, "ep_0619.mkv");
        assert_eq!(p619.as_deref(), Some("/BatchDrive/Movies/2026/ep_0619.mkv"));

        let (_, proot) = snapshots.get("drv_batch").unwrap();
        assert_eq!(proot.as_deref(), Some("/BatchDrive"));

        let (nt, pt) = snapshots.get("file_trashed").unwrap();
        assert!(nt.trashed);
        assert!(pt.is_none(), "trashed node must resolve to None path");

        let (no, po) = snapshots.get("file_orphan").unwrap();
        assert_eq!(no.parent_id, "missing_parent");
        assert!(po.is_none(), "orphan node must resolve to None path");
    }
}
