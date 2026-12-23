use super::super::super::map_cloud_node_row;
use super::sql::ACTIVE_DESCENDANTS_SINGLE_DIR_SQL;
use crate::db::SQLITE_IN_CHUNK_SIZE;
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, Connection};

pub(in super::super) fn query_active_descendants_for_dirs(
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
