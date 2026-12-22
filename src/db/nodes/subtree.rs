use super::{map_cloud_node_row, UPSERT_GD_NODE_SQL};
use crate::db::{BlockingReadDb, BlockingWriteDb, Database, SQLITE_IN_CHUNK_SIZE};
use crate::models::CloudNode;
use crate::path_utils::{sanitize_windows_local_segment, segment_needs_windows_sanitize_fallback};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::collections::{HashMap, HashSet, VecDeque};

const FIND_FOLDER_CHILD_EXACT_SQL: &str = "SELECT id FROM gd_nodes
     WHERE drive_id = ?1 AND parent_id = ?2
       AND name = ?3
       AND is_dir = 1 AND trashed = 0
     LIMIT 1";

const FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL: &str = "SELECT id FROM gd_nodes
     WHERE drive_id = ?1 AND parent_id = ?2
       AND (name = ?3 OR REPLACE(name, '/', '／') = ?3)
       AND is_dir = 1 AND trashed = 0
     LIMIT 1";

const FIND_FOLDER_CHILDREN_BY_PARENT_SQL: &str = "SELECT id, name FROM gd_nodes
     WHERE drive_id = ?1 AND parent_id = ?2
       AND is_dir = 1 AND trashed = 0";

const ACTIVE_DESCENDANTS_SINGLE_DIR_SQL: &str = "WITH RECURSIVE sub(id, is_dir) AS (
        SELECT g.id, g.is_dir
        FROM gd_nodes g
        WHERE g.drive_id = ?1
          AND g.parent_id = ?2
          AND g.trashed = 0
          AND g.id != ?1
        UNION
        SELECT c.id, c.is_dir
        FROM sub s
        CROSS JOIN gd_nodes c
        WHERE s.is_dir = 1
          AND c.drive_id = ?1
          AND c.parent_id = s.id
          AND c.trashed = 0
          AND c.id != ?1
    )
    SELECT n.id, n.drive_id, n.parent_id, n.name, n.mime_type, n.is_dir, n.size,
           n.md5_checksum, n.modified_time, n.shortcut_target_id, n.shortcut_target_mime, n.trashed
    FROM sub s
    CROSS JOIN gd_nodes n
    WHERE n.id = s.id";

fn segment_needs_sanitize_fallback(seg: &str) -> bool {
    segment_needs_sanitize_fallback_with_mode(seg, cfg!(windows))
}

fn segment_needs_sanitize_fallback_with_mode(seg: &str, windows_fallback: bool) -> bool {
    seg == "_"
        || seg.contains(['\u{FF0F}', '\u{FF3C}', '\u{FF0E}'])
        || (windows_fallback && segment_needs_windows_sanitize_fallback(seg))
}

fn node_name_matches_segment(node_name: &str, seg: &str, windows_fallback: bool) -> bool {
    if node_name == seg {
        return true;
    }
    let drive_sanitized = Database::sanitize_drive_segment(node_name);
    if drive_sanitized == seg {
        return true;
    }
    windows_fallback && sanitize_windows_local_segment(&drive_sanitized) == seg
}

fn find_folder_child_with_windows_fallback(
    conn: &Connection,
    drive_id: &str,
    parent_id: &str,
    seg: &str,
) -> Result<Option<String>> {
    let mut stmt = conn.prepare_cached(FIND_FOLDER_CHILDREN_BY_PARENT_SQL)?;
    let rows = stmt.query_map(params![drive_id, parent_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (id, name) = row?;
        if node_name_matches_segment(&name, seg, true) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

fn query_matching_children_for_parents(
    conn: &Connection,
    drive_id: &str,
    parent_ids: &[String],
    seg: &str,
    dirs_only: bool,
) -> Result<Vec<CloudNode>> {
    let mut matched = Vec::new();
    let dir_clause = if dirs_only { " AND is_dir = 1" } else { "" };
    if segment_needs_sanitize_fallback(seg) {
        for chunk in parent_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = (2..=chunk.len() + 1)
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE drive_id = ?1
                   AND parent_id IN ({})
                   AND trashed = 0
                   AND id != ?1{}",
                placeholders, dir_clause
            );
            let mut stmt = conn.prepare(&sql)?;
            let params_iter = std::iter::once(drive_id).chain(chunk.iter().map(String::as_str));
            let rows =
                stmt.query_map(rusqlite::params_from_iter(params_iter), map_cloud_node_row)?;
            for r in rows {
                let node = r?;
                if node_name_matches_segment(&node.name, seg, cfg!(windows)) {
                    matched.push(node);
                }
            }
        }
    } else {
        for chunk in parent_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = (3..=chunk.len() + 2)
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE drive_id = ?1
                   AND parent_id IN ({})
                   AND name = ?2
                   AND trashed = 0
                   AND id != ?1{}",
                placeholders, dir_clause
            );
            let mut stmt = conn.prepare(&sql)?;
            let params_iter = [drive_id, seg]
                .into_iter()
                .chain(chunk.iter().map(String::as_str));
            let rows =
                stmt.query_map(rusqlite::params_from_iter(params_iter), map_cloud_node_row)?;
            for r in rows {
                matched.push(r?);
            }
        }
    }
    Ok(matched)
}

fn query_direct_children_for_parents(
    conn: &Connection,
    drive_id: &str,
    parent_ids: &[String],
) -> Result<Vec<CloudNode>> {
    let mut out = Vec::new();
    for chunk in parent_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
        let placeholders = (2..=chunk.len() + 1)
            .map(|i| format!("?{}", i))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                    md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
             FROM gd_nodes
             WHERE drive_id = ?1
               AND parent_id IN ({})
               AND trashed = 0
               AND id != ?1",
            placeholders
        );
        let mut stmt = conn.prepare(&sql)?;
        let params_iter = std::iter::once(drive_id).chain(chunk.iter().map(String::as_str));
        let rows = stmt.query_map(rusqlite::params_from_iter(params_iter), map_cloud_node_row)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

fn query_active_descendants_for_dirs(
    conn: &Connection,
    drive_id: &str,
    dir_ids: &[String],
) -> Result<Vec<CloudNode>> {
    let mut out = Vec::new();
    for chunk in dir_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
        if let [single_dir] = chunk {
            let mut stmt = conn.prepare_cached(ACTIVE_DESCENDANTS_SINGLE_DIR_SQL)?;
            let rows = stmt.query_map(params![drive_id, single_dir], map_cloud_node_row)?;
            for r in rows {
                out.push(r?);
            }
            continue;
        }
        let placeholders = (2..=chunk.len() + 1)
            .map(|i| format!("?{}", i))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT g.id, g.is_dir
                FROM gd_nodes g
                WHERE g.drive_id = ?1
                  AND g.parent_id IN ({})
                  AND g.trashed = 0
                  AND g.id != ?1
                UNION
                SELECT c.id, c.is_dir
                FROM sub s
                CROSS JOIN gd_nodes c
                WHERE s.is_dir = 1
                  AND c.drive_id = ?1
                  AND c.parent_id = s.id
                  AND c.trashed = 0
                  AND c.id != ?1
            )
            SELECT n.id, n.drive_id, n.parent_id, n.name, n.mime_type, n.is_dir, n.size,
                   n.md5_checksum, n.modified_time, n.shortcut_target_id, n.shortcut_target_mime, n.trashed
            FROM sub s
            CROSS JOIN gd_nodes n
            WHERE n.id = s.id",
            placeholders
        );
        let mut stmt = conn.prepare(&sql)?;
        let params_iter = std::iter::once(drive_id).chain(chunk.iter().map(String::as_str));
        let rows = stmt.query_map(rusqlite::params_from_iter(params_iter), map_cloud_node_row)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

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
            .query_row(
                "SELECT id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                 FROM gd_nodes
                 WHERE id = ?1 AND drive_id = ?1 AND trashed = 0",
                params![drive_id],
                map_cloud_node_row,
            )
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
        let file_count: i64 = conn.query_row(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT id, is_dir FROM gd_nodes WHERE id = ?1
                UNION
                SELECT g.id, g.is_dir
                FROM sub s
                CROSS JOIN gd_nodes g
                WHERE s.is_dir = 1 AND g.parent_id = s.id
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
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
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

    pub fn list_sibling_ids_by_parent_and_names(
        &self,
        drive_id: &str,
        parent_name_pairs: &[(String, String)],
    ) -> Result<HashMap<(String, String), Vec<String>>> {
        let mut out: HashMap<(String, String), Vec<String>> = HashMap::new();
        if parent_name_pairs.is_empty() {
            return Ok(out);
        }

        let mut names_by_parent: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut seen_by_parent: HashMap<&str, HashSet<&str>> = HashMap::new();
        for (parent_id, name) in parent_name_pairs {
            if parent_id.is_empty() || name.is_empty() {
                continue;
            }
            if seen_by_parent
                .entry(parent_id.as_str())
                .or_default()
                .insert(name.as_str())
            {
                names_by_parent
                    .entry(parent_id.as_str())
                    .or_default()
                    .push(name.as_str());
            }
        }
        if names_by_parent.is_empty() {
            return Ok(out);
        }

        let conn = self.read_conn()?;
        for (parent_id, names) in names_by_parent {
            for chunk in names.chunks(SQLITE_IN_CHUNK_SIZE) {
                let placeholders = (3..=chunk.len() + 2)
                    .map(|i| format!("?{}", i))
                    .collect::<Vec<_>>()
                    .join(", ");
                let sql = format!(
                    "SELECT id, name
                     FROM gd_nodes
                     WHERE drive_id = ?1 AND parent_id = ?2 AND name IN ({}) AND trashed = 0",
                    placeholders
                );
                let mut stmt = conn.prepare_cached(&sql)?;
                let params_iter = [drive_id, parent_id]
                    .into_iter()
                    .chain(chunk.iter().copied());
                let rows = stmt.query_map(rusqlite::params_from_iter(params_iter), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })?;
                for r in rows {
                    let (id, name) = r?;
                    out.entry((parent_id.to_string(), name))
                        .or_default()
                        .push(id);
                }
            }
        }
        Ok(out)
    }

    pub fn list_direct_children_alive(
        &self,
        drive_id: &str,
        parent_id: &str,
    ) -> Result<Vec<CloudNode>> {
        #[cfg(test)]
        self.inner
            .query_stats
            .list_direct_children_alive_calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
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

    #[allow(dead_code)]
    pub fn find_surviving_sibling(
        &self,
        drive_id: &str,
        parent_id: &str,
        name: &str,
        excluded_id: &str,
    ) -> Result<Option<CloudNode>> {
        let conn = self.read_conn()?;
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
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "WITH RECURSIVE sub(id, is_dir) AS (
                SELECT g.id, g.is_dir
                FROM gd_nodes g
                WHERE g.drive_id = ?1 AND g.parent_id = ?2 AND g.trashed = 0
                UNION
                SELECT c.id, c.is_dir
                FROM sub s
                CROSS JOIN gd_nodes c
                WHERE s.is_dir = 1
                  AND c.drive_id = ?1
                  AND c.parent_id = s.id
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

    pub fn find_folder_id_by_path(
        &self,
        drive_id: &str,
        cloud_path: &str,
    ) -> Result<Option<String>> {
        self.find_folder_id_by_path_with_mode(drive_id, cloud_path, cfg!(windows))
    }

    pub(crate) fn find_folder_id_by_path_with_mode(
        &self,
        drive_id: &str,
        cloud_path: &str,
        windows_fallback: bool,
    ) -> Result<Option<String>> {
        let trimmed = cloud_path.trim().trim_matches('/');
        if trimmed.is_empty() {
            return Ok(Some(drive_id.to_string()));
        }
        let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
        let conn = self.read_conn()?;
        let Some(root_node) = Self::get_node_on_conn(&conn, drive_id)? else {
            return Ok(None);
        };
        let mut idx = 0;
        if !segments.is_empty()
            && node_name_matches_segment(&root_node.name, segments[0], windows_fallback)
        {
            idx = 1;
        }
        let mut cur_id = drive_id.to_string();
        for seg in &segments[idx..] {
            let next: Option<String> = if windows_fallback {
                let exact: Option<String> = conn
                    .query_row(
                        FIND_FOLDER_CHILD_EXACT_SQL,
                        params![drive_id, cur_id, seg],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exact.is_some() {
                    exact
                } else if segment_needs_sanitize_fallback_with_mode(seg, true) {
                    find_folder_child_with_windows_fallback(&conn, drive_id, &cur_id, seg)?
                } else {
                    None
                }
            } else {
                let sql = if seg.contains('\u{FF0F}') {
                    FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL
                } else {
                    FIND_FOLDER_CHILD_EXACT_SQL
                };
                conn.query_row(sql, params![drive_id, cur_id, seg], |r| r.get(0))
                    .optional()?
            };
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
        self.find_folder_ids_by_paths_with_mode(drive_id, cloud_paths, cfg!(windows))
    }

    pub(crate) fn find_folder_ids_by_paths_with_mode(
        &self,
        drive_id: &str,
        cloud_paths: &[String],
        windows_fallback: bool,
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

        let conn = self.read_conn()?;
        let Some(root_node) = Self::get_node_on_conn(&conn, drive_id)? else {
            for cloud_path in non_empty_paths {
                out.insert(cloud_path.clone(), None);
            }
            return Ok(out);
        };

        let mut exact_stmt = conn.prepare(FIND_FOLDER_CHILD_EXACT_SQL)?;
        let mut fallback_stmt: Option<rusqlite::Statement<'_>> = None;
        let mut child_cache: HashMap<(String, String), Option<String>> = HashMap::new();

        for cloud_path in non_empty_paths {
            if out.contains_key(cloud_path) {
                continue;
            }
            let trimmed = cloud_path.trim().trim_matches('/');
            let segments: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
            let idx = usize::from(
                !segments.is_empty()
                    && node_name_matches_segment(&root_node.name, segments[0], windows_fallback),
            );
            let mut cur_id = drive_id.to_string();
            let mut found = true;
            for seg in &segments[idx..] {
                let key = (cur_id.clone(), (*seg).to_string());
                let next = if let Some(cached) = child_cache.get(&key) {
                    cached.clone()
                } else {
                    let queried: Option<String> = if windows_fallback {
                        let exact: Option<String> = exact_stmt
                            .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                            .optional()?;
                        if exact.is_some() {
                            exact
                        } else if segment_needs_sanitize_fallback_with_mode(seg, true) {
                            find_folder_child_with_windows_fallback(&conn, drive_id, &cur_id, seg)?
                        } else {
                            None
                        }
                    } else if seg.contains('\u{FF0F}') {
                        let stmt = match fallback_stmt.as_mut() {
                            Some(s) => s,
                            None => fallback_stmt
                                .insert(conn.prepare(FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL)?),
                        };
                        stmt.query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                            .optional()?
                    } else {
                        exact_stmt
                            .query_row(params![drive_id, cur_id, seg], |r| r.get(0))
                            .optional()?
                    };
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
        let conn = self.read_conn()?;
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
            let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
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
