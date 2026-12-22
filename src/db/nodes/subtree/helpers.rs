use super::super::map_cloud_node_row;
use crate::db::{Database, SQLITE_IN_CHUNK_SIZE};
use crate::models::CloudNode;
use crate::path_utils::{sanitize_windows_local_segment, segment_needs_windows_sanitize_fallback};
use anyhow::Result;
use rusqlite::{params, Connection};

pub(super) const FIND_FOLDER_CHILD_EXACT_SQL: &str = "SELECT id FROM gd_nodes
     WHERE drive_id = ?1 AND parent_id = ?2
       AND name = ?3
       AND is_dir = 1 AND trashed = 0
     LIMIT 1";

pub(super) const FIND_FOLDER_CHILD_WITH_SLASH_FALLBACK_SQL: &str = "SELECT id FROM gd_nodes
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

pub(super) fn segment_needs_sanitize_fallback(seg: &str) -> bool {
    segment_needs_sanitize_fallback_with_mode(seg, cfg!(windows))
}

pub(super) fn segment_needs_sanitize_fallback_with_mode(seg: &str, windows_fallback: bool) -> bool {
    seg == "_"
        || seg.contains(['\u{FF0F}', '\u{FF3C}', '\u{FF0E}'])
        || (windows_fallback && segment_needs_windows_sanitize_fallback(seg))
}

pub(super) fn node_name_matches_segment(
    node_name: &str,
    seg: &str,
    windows_fallback: bool,
) -> bool {
    if node_name == seg {
        return true;
    }
    let drive_sanitized = Database::sanitize_drive_segment(node_name);
    if drive_sanitized == seg {
        return true;
    }
    windows_fallback && sanitize_windows_local_segment(&drive_sanitized) == seg
}

pub(super) fn find_folder_child_with_windows_fallback(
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

pub(super) fn query_matching_children_for_parents(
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

pub(super) fn query_direct_children_for_parents(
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

pub(super) fn query_active_descendants_for_dirs(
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
