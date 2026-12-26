use crate::db::nodes::UPSERT_GD_NODE_SQL;
use crate::models::CloudNode;
use anyhow::Result;
use rusqlite::{params, Transaction};
use std::collections::HashSet;

const DELETE_NODE_SUBTREE_SQL: &str = "WITH RECURSIVE sub(id, is_dir) AS (
        SELECT id, is_dir FROM gd_nodes WHERE id = ?1
        UNION
        SELECT g.id, g.is_dir
        FROM sub s
        CROSS JOIN gd_nodes g
        WHERE s.is_dir = 1 AND g.parent_id = s.id
     )
     DELETE FROM gd_nodes WHERE id IN (SELECT id FROM sub)";

pub(super) const COUNT_ALIVE_DRIVE_NODES_SQL: &str =
    "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0";

pub(super) const UPDATE_DRIVE_TOTAL_NODES_SQL: &str =
    "UPDATE gd_drives SET total_nodes = ?2 WHERE drive_id = ?1";

pub(super) fn upsert_nodes_on_tx(tx: &Transaction<'_>, upserts: &[CloudNode]) -> Result<()> {
    if upserts.is_empty() {
        return Ok(());
    }
    let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
    for n in upserts {
        stmt.execute(params![
            n.id,
            n.drive_id,
            n.parent_id,
            n.name,
            n.mime_type,
            i32::from(n.is_dir),
            n.size,
            n.md5_checksum,
            n.modified_time,
            n.shortcut_target_id,
            n.shortcut_target_mime,
            i32::from(n.trashed),
        ])?;
    }
    Ok(())
}

pub(super) fn update_node_parents_on_tx(
    tx: &Transaction<'_>,
    parent_updates: &[(String, String)],
) -> Result<()> {
    if parent_updates.is_empty() {
        return Ok(());
    }
    let mut stmt = tx.prepare_cached("UPDATE gd_nodes SET parent_id = ?2 WHERE id = ?1")?;
    for (file_id, new_parent_id) in parent_updates {
        if file_id.is_empty() {
            continue;
        }
        stmt.execute(params![file_id, new_parent_id])?;
    }
    Ok(())
}

pub(super) fn delete_node_subtrees_on_tx(
    tx: &Transaction<'_>,
    deleted_dir_ids: &[String],
) -> Result<()> {
    if deleted_dir_ids.is_empty() {
        return Ok(());
    }
    let mut seen = HashSet::with_capacity(deleted_dir_ids.len());
    let mut del_dir_stmt = tx.prepare_cached(DELETE_NODE_SUBTREE_SQL)?;
    for folder_id in deleted_dir_ids {
        if folder_id.is_empty() || !seen.insert(folder_id.as_str()) {
            continue;
        }
        del_dir_stmt.execute(params![folder_id])?;
    }
    Ok(())
}

pub(super) fn delete_nodes_by_ids_on_tx(
    tx: &Transaction<'_>,
    deleted_file_ids: &[String],
) -> Result<()> {
    if deleted_file_ids.is_empty() {
        return Ok(());
    }
    let mut seen = HashSet::with_capacity(deleted_file_ids.len());
    let mut del_stmt = tx.prepare_cached("DELETE FROM gd_nodes WHERE id = ?1")?;
    for fid in deleted_file_ids {
        if fid.is_empty() || !seen.insert(fid.as_str()) {
            continue;
        }
        del_stmt.execute(params![fid])?;
    }
    Ok(())
}

pub(super) fn count_alive_drive_nodes_on_tx(tx: &Transaction<'_>, drive_id: &str) -> Result<i64> {
    Ok(tx.query_row(COUNT_ALIVE_DRIVE_NODES_SQL, params![drive_id], |r| r.get(0))?)
}

pub(super) fn refresh_drive_node_counts_on_tx(
    tx: &Transaction<'_>,
    refresh_drive_ids: &[String],
) -> Result<()> {
    if refresh_drive_ids.is_empty() {
        return Ok(());
    }
    let mut seen_drives = HashSet::with_capacity(refresh_drive_ids.len());
    let mut count_stmt = tx.prepare_cached(COUNT_ALIVE_DRIVE_NODES_SQL)?;
    let mut upd_stmt = tx.prepare_cached(UPDATE_DRIVE_TOTAL_NODES_SQL)?;
    for drive_id in refresh_drive_ids {
        if drive_id.is_empty() || !seen_drives.insert(drive_id.as_str()) {
            continue;
        }
        let alive_count: i64 = count_stmt.query_row(params![drive_id], |r| r.get(0))?;
        upd_stmt.execute(params![drive_id, alive_count])?;
    }
    Ok(())
}
