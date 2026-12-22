use super::{map_cloud_node_row, AncestorRow};
use crate::db::{BlockingReadDb, Database, SQLITE_IN_CHUNK_SIZE};
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::Ordering;

impl BlockingReadDb {
    pub fn get_node(&self, id: &str) -> Result<Option<CloudNode>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .get_node_calls
            .fetch_add(1, Ordering::Relaxed);
        let conn = self.read_conn()?;
        Self::get_node_on_conn(&conn, id)
    }

    pub(super) fn get_node_on_conn(conn: &Connection, id: &str) -> Result<Option<CloudNode>> {
        conn.query_row(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes WHERE id = ?1",
            params![id],
            map_cloud_node_row,
        )
        .optional()
        .map_err(Into::into)
    }

    pub fn resolve_node_path(&self, id: &str) -> Result<Option<String>> {
        let conn = self.read_conn()?;
        Self::resolve_node_path_on_conn(&conn, id)
    }

    pub(in crate::db) fn resolve_node_path_on_conn(
        conn: &Connection,
        id: &str,
    ) -> Result<Option<String>> {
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

    pub(in crate::db) fn resolve_ancestor_path_cached<F>(
        start_id: &str,
        cache: &mut HashMap<String, Option<String>>,
        fetch_node: &mut F,
    ) -> Result<Option<String>>
    where
        F: FnMut(&str) -> Result<Option<AncestorRow>>,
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

    pub(in crate::db) fn resolve_matched_node_path_cached<F>(
        n: &CloudNode,
        cache: &mut HashMap<String, Option<String>>,
        fetch_node: &mut F,
    ) -> Result<String>
    where
        F: FnMut(&str) -> Result<Option<AncestorRow>>,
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

    pub(in crate::db) fn resolve_nodes_paths_on_conn(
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

    pub(in crate::db) fn resolve_node_paths_by_ids_on_conn(
        conn: &Connection,
        ids: &[String],
    ) -> Result<HashMap<String, Option<String>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut cache: HashMap<String, Option<String>> = HashMap::with_capacity(ids.len());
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

        let mut out = HashMap::with_capacity(ids.len());
        for id in ids {
            if out.contains_key(id) {
                continue;
            }
            let resolved = Self::resolve_ancestor_path_cached(id, &mut cache, &mut fetch_node)?;
            out.insert(id.clone(), resolved);
        }
        Ok(out)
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

        #[cfg(test)]
        self.inner
            .query_stats
            .get_nodes_with_paths_batch_calls
            .fetch_add(1, Ordering::Relaxed);

        let conn = self.read_conn()?;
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
            let rows = stmt.query_map(
                rusqlite::params_from_iter(chunk.iter().copied()),
                map_cloud_node_row,
            )?;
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
