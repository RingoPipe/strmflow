use super::super::{map_cloud_node_row, AncestorRow};
use super::{map_ancestor_row, ANCESTOR_NODE_SQL};
use crate::db::{BlockingReadDb, Database, SQLITE_IN_CHUNK_SIZE};
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::Ordering;

impl BlockingReadDb {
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
        let nodes_by_id = load_nodes_by_ids_chunked(&conn, &unique_ids)?;
        if nodes_by_id.is_empty() {
            return Ok(HashMap::new());
        }

        let mut path_cache: HashMap<String, Option<String>> =
            HashMap::with_capacity(nodes_by_id.len());
        let mut anc_stmt = conn.prepare_cached(ANCESTOR_NODE_SQL)?;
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
                .query_row(params![id], map_ancestor_row)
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

fn load_nodes_by_ids_chunked(
    conn: &Connection,
    unique_ids: &[&str],
) -> Result<HashMap<String, CloudNode>> {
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
    Ok(nodes_by_id)
}
