use super::super::AncestorRow;
use super::{map_ancestor_row, ANCESTOR_NODE_SQL};
use crate::db::{BlockingReadDb, Database};
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};

impl BlockingReadDb {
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
        let mut stmt = conn.prepare_cached(ANCESTOR_NODE_SQL)?;
        let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
            stmt.query_row(params![id], map_ancestor_row)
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
        let mut stmt = conn.prepare_cached(ANCESTOR_NODE_SQL)?;
        let mut fetch_node = |id: &str| -> Result<Option<AncestorRow>> {
            stmt.query_row(params![id], map_ancestor_row)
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
}
