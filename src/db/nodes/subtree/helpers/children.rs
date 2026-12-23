use super::super::super::map_cloud_node_row;
use super::segment::{node_name_matches_segment, segment_needs_sanitize_fallback};
use super::sql::FIND_FOLDER_CHILDREN_BY_PARENT_SQL;
use crate::db::SQLITE_IN_CHUNK_SIZE;
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, Connection};

pub(in super::super) fn find_folder_child_with_windows_fallback(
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

pub(in super::super) fn query_matching_children_for_parents(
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

pub(in super::super) fn query_direct_children_for_parents(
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
