use super::super::{build_in_placeholders, map_cloud_node_row, AncestorRow};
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
        let mut unique_ids: Vec<&str> = Vec::with_capacity(file_ids.len());
        let mut seen: HashSet<&str> = HashSet::with_capacity(file_ids.len());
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

        for (id, n) in &nodes_by_id {
            if path_cache.contains_key(id) {
                continue;
            }
            if n.trashed {
                path_cache.insert(id.clone(), None);
                continue;
            }
            let seg = Database::sanitize_drive_segment(&n.name);
            let resolved = if n.parent_id.is_empty() || n.id == n.drive_id {
                Some(format!("/{}", seg))
            } else if n.parent_id == n.id {
                None
            } else {
                Self::resolve_ancestor_path_cached(&n.parent_id, &mut path_cache, &mut fetch_node)?
                    .map(|parent_path| format!("{}/{}", parent_path, seg))
            };
            path_cache.insert(id.clone(), resolved);
        }

        let mut out = HashMap::with_capacity(nodes_by_id.len());
        for (id, node) in nodes_by_id {
            let path = path_cache.remove(&id).flatten();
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
        let placeholders = build_in_placeholders(1, chunk.len());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::{sample_drive, sample_node};
    use tempfile::TempDir;

    #[test]
    fn get_nodes_with_paths_batch_handles_dedup_cycles_trashed_and_multi_chunk() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("paths_batch.db")).expect("open db");
        let drive = sample_drive("drv_pb", "PathsDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");

        let mut trashed_dir = sample_node("d_trashed", "drv_pb", "drv_pb", "TrashDir", true);
        trashed_dir.trashed = true;
        let child_of_trashed = sample_node("f_in_trash", "drv_pb", "d_trashed", "gone.mkv", false);
        let self_cycle = sample_node("d_self", "drv_pb", "d_self", "SelfLoop", true);

        let mut nodes = vec![
            sample_node("d_movies", "drv_pb", "drv_pb", "Movies", true),
            trashed_dir,
            child_of_trashed,
            self_cycle,
        ];
        let total_files = SQLITE_IN_CHUNK_SIZE + 5;
        for i in 0..total_files {
            nodes.push(sample_node(
                &format!("f_{i}"),
                "drv_pb",
                "d_movies",
                &format!("ep_{i}.mkv"),
                false,
            ));
        }
        db.blocking()
            .replace_drive_tree(&drive, &nodes)
            .expect("replace drive tree");

        let mut owned_ids: Vec<String> = (0..total_files).map(|i| format!("f_{i}")).collect();
        owned_ids.extend([
            String::new(),
            "f_0".to_string(),
            "d_movies".to_string(),
            "d_trashed".to_string(),
            "f_in_trash".to_string(),
            "d_self".to_string(),
            "missing_id".to_string(),
        ]);
        let id_refs: Vec<&str> = owned_ids.iter().map(String::as_str).collect();

        let res = db
            .blocking()
            .get_nodes_with_paths_batch(&id_refs)
            .expect("batch load");
        assert_eq!(res.len(), total_files + 4);
        assert_eq!(res["d_movies"].1.as_deref(), Some("/PathsDrive/Movies"));
        assert_eq!(res["f_0"].1.as_deref(), Some("/PathsDrive/Movies/ep_0.mkv"));
        assert_eq!(
            res[&format!("f_{}", total_files - 1)].1.as_deref(),
            Some(format!("/PathsDrive/Movies/ep_{}.mkv", total_files - 1).as_str())
        );
        assert_eq!(res["d_trashed"].1, None);
        assert_eq!(res["f_in_trash"].1, None);
        assert_eq!(res["d_self"].1, None);
        assert!(!res.contains_key("missing_id"));
    }
}
