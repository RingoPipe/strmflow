use super::mutations::upsert_drive_row_on_tx;
use crate::db::nodes::UPSERT_GD_NODE_SQL;
use crate::db::schema::{
    should_use_bulk_fts5_rebuild_for_replace, DROP_GD_NODES_FTS5_TRIGGERS_SQL,
    GD_NODES_FTS5_TRIGGERS_SQL,
};
use crate::db::BlockingWriteDb;
use crate::models::{CloudNode, DriveRecord};
use anyhow::Result;
use chrono::Utc;
use rusqlite::params;

fn replace_drive_nodes_on_tx(
    tx: &rusqlite::Transaction<'_>,
    drive: &DriveRecord,
    nodes: &[CloudNode],
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM gd_nodes WHERE drive_id = ?1",
        params![drive.drive_id],
    )?;
    tx.execute(
        "INSERT INTO gd_nodes (
            id, drive_id, parent_id, name, mime_type, is_dir, size,
            md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
        ) VALUES (?1, ?1, '', ?2, 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0)",
        params![drive.drive_id, drive.drive_name],
    )?;
    {
        let mut stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
        for n in nodes {
            stmt.execute(params![
                n.id,
                n.drive_id,
                n.parent_id,
                n.name,
                n.mime_type,
                if n.is_dir { 1 } else { 0 },
                n.size,
                n.md5_checksum,
                n.modified_time,
                n.shortcut_target_id,
                n.shortcut_target_mime,
                if n.trashed { 1 } else { 0 },
            ])?;
        }
    }
    let alive_count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1 AND id != ?1 AND trashed = 0",
        params![drive.drive_id],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE gd_drives SET start_page_token = ?2, total_nodes = ?3, last_full_sync_at = ?4
         WHERE drive_id = ?1",
        params![
            drive.drive_id,
            drive.start_page_token,
            alive_count,
            Utc::now().to_rfc3339()
        ],
    )?;
    Ok(())
}

impl BlockingWriteDb {
    pub fn replace_drive_tree(&self, drive: &DriveRecord, nodes: &[CloudNode]) -> Result<()> {
        self.with_immediate_tx(|tx| {
            let use_bulk_fts5_rebuild = if self.inner.fts5_trigram_enabled {
                let existing_drive_nodes: usize = tx
                    .query_row(
                        "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1",
                        params![drive.drive_id],
                        |r| r.get::<_, i64>(0),
                    )?
                    .max(0) as usize;
                let total_nodes: usize = tx
                    .query_row("SELECT COUNT(*) FROM gd_nodes", [], |r| r.get::<_, i64>(0))?
                    .max(0) as usize;
                should_use_bulk_fts5_rebuild_for_replace(
                    existing_drive_nodes,
                    nodes.len(),
                    total_nodes,
                )
            } else {
                false
            };
            if use_bulk_fts5_rebuild {
                tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
            }
            replace_drive_nodes_on_tx(tx, drive, nodes)?;
            if use_bulk_fts5_rebuild {
                tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
                tx.execute(
                    "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                    [],
                )?;
            }
            Ok(())
        })
    }

    /// Atomically imports multiple drives, their node trees, and FTS5 index updates
    /// inside a single IMMEDIATE transaction so a failure on any drive rolls back all.
    pub fn import_drive_trees_atomic(&self, batch: &[(DriveRecord, Vec<CloudNode>)]) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        self.with_immediate_tx(|tx| {
            let use_bulk_fts5_rebuild = if self.inner.fts5_trigram_enabled {
                let mut existing_drive_nodes = 0usize;
                let mut incoming_nodes = 0usize;
                for (drive, nodes) in batch {
                    let existing: usize = tx
                        .query_row(
                            "SELECT COUNT(*) FROM gd_nodes WHERE drive_id = ?1",
                            params![drive.drive_id],
                            |r| r.get::<_, i64>(0),
                        )?
                        .max(0) as usize;
                    existing_drive_nodes = existing_drive_nodes.saturating_add(existing);
                    incoming_nodes = incoming_nodes.saturating_add(nodes.len());
                }
                let total_nodes: usize = tx
                    .query_row("SELECT COUNT(*) FROM gd_nodes", [], |r| r.get::<_, i64>(0))?
                    .max(0) as usize;
                should_use_bulk_fts5_rebuild_for_replace(
                    existing_drive_nodes,
                    incoming_nodes,
                    total_nodes,
                )
            } else {
                false
            };
            if use_bulk_fts5_rebuild {
                tx.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL)?;
            }
            for (drive, nodes) in batch {
                upsert_drive_row_on_tx(tx, drive)?;
                replace_drive_nodes_on_tx(tx, drive, nodes)?;
            }
            if use_bulk_fts5_rebuild {
                tx.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL)?;
                tx.execute(
                    "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild')",
                    [],
                )?;
            }
            Ok(())
        })
    }
}
