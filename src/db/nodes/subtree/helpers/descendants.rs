use super::super::super::{build_in_placeholders, map_cloud_node_row};
use super::sql::ACTIVE_DESCENDANTS_SINGLE_DIR_SQL;
use crate::db::SQLITE_IN_CHUNK_SIZE;
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, Connection};
use std::collections::HashSet;

pub(in super::super) fn query_active_descendants_for_dirs(
    conn: &Connection,
    drive_id: &str,
    dir_ids: &[String],
) -> Result<Vec<CloudNode>> {
    let mut unique_dirs: Vec<&str> = Vec::with_capacity(dir_ids.len());
    let mut seen_dirs: HashSet<&str> = HashSet::with_capacity(dir_ids.len());
    for dir_id in dir_ids {
        if !dir_id.is_empty() && seen_dirs.insert(dir_id.as_str()) {
            unique_dirs.push(dir_id.as_str());
        }
    }
    if unique_dirs.is_empty() {
        return Ok(Vec::new());
    }

    let multi_chunk = unique_dirs.len() > SQLITE_IN_CHUNK_SIZE;
    let mut seen_out: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for chunk in unique_dirs.chunks(SQLITE_IN_CHUNK_SIZE) {
        if let [single_dir] = chunk {
            let mut stmt = conn.prepare_cached(ACTIVE_DESCENDANTS_SINGLE_DIR_SQL)?;
            let rows = stmt.query_map(params![drive_id, single_dir], map_cloud_node_row)?;
            for r in rows {
                let node = r?;
                if !multi_chunk || seen_out.insert(node.id.clone()) {
                    out.push(node);
                }
            }
            continue;
        }
        let placeholders = build_in_placeholders(2, chunk.len());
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
        let params_iter = std::iter::once(drive_id).chain(chunk.iter().copied());
        let rows = stmt.query_map(rusqlite::params_from_iter(params_iter), map_cloud_node_row)?;
        for r in rows {
            let node = r?;
            if !multi_chunk || seen_out.insert(node.id.clone()) {
                out.push(node);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::db::test_helpers::{sample_drive, sample_node};
    use crate::db::Database;
    use tempfile::TempDir;

    #[test]
    fn list_active_descendants_for_dirs_dedups_inputs_and_handles_cycles() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("descendants_edge.db")).expect("open db");
        let drive = sample_drive("drv_desc", "DescDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");
        db.blocking()
            .replace_drive_tree(
                &drive,
                &[
                    sample_node("d_a", "drv_desc", "drv_desc", "A", true),
                    sample_node("d_b", "drv_desc", "d_a", "B", true),
                    sample_node("f_leaf", "drv_desc", "d_b", "leaf.mkv", false),
                    sample_node("cyc_1", "drv_desc", "cyc_2", "C1", true),
                    sample_node("cyc_2", "drv_desc", "cyc_1", "C2", true),
                ],
            )
            .expect("replace drive tree");

        let read = db.blocking();
        assert!(read
            .list_active_descendants_for_dirs("drv_desc", &[String::new()])
            .expect("blank dir id")
            .is_empty());

        // Duplicate dir_ids and nested parent/child dir_ids must not yield duplicate nodes.
        let mut ids: Vec<String> = read
            .list_active_descendants_for_dirs(
                "drv_desc",
                &[
                    "d_a".to_string(),
                    "d_a".to_string(),
                    "d_b".to_string(),
                    String::new(),
                ],
            )
            .expect("dedup descendants")
            .into_iter()
            .map(|n| n.id)
            .collect();
        ids.sort();
        assert_eq!(ids, vec!["d_b", "f_leaf"]);

        // Cyclic parent_id rows must terminate cleanly without infinite recursion.
        let mut cyc_ids: Vec<String> = read
            .list_active_descendants_for_dirs("drv_desc", &["cyc_1".to_string()])
            .expect("cyclic descendants")
            .into_iter()
            .map(|n| n.id)
            .collect();
        cyc_ids.sort();
        assert_eq!(cyc_ids, vec!["cyc_1", "cyc_2"]);
    }
}
