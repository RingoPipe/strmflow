use crate::db::{BlockingReadDb, BlockingWriteDb};
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossDriveMoveStashRecord {
    pub id: String,
    pub src_drive_id: String,
    pub src_task_id: String,
    pub file_id: String,
    pub is_dir: bool,
    pub item_name: String,
    pub src_rel_path: String,
    pub src_local_path: String,
    pub stash_dir_path: String,
    pub fingerprint_json: String,
    pub meta_count: usize,
    pub created_at: i64,
    pub expires_at: i64,
    pub claimed_by_drive_id: String,
    pub claimed_at: Option<i64>,
}

fn map_stash_row(row: &Row<'_>) -> rusqlite::Result<CrossDriveMoveStashRecord> {
    let is_dir_int: i64 = row.get(4)?;
    let meta_count_int: i64 = row.get(10)?;
    Ok(CrossDriveMoveStashRecord {
        id: row.get(0)?,
        src_drive_id: row.get(1)?,
        src_task_id: row.get(2)?,
        file_id: row.get(3)?,
        is_dir: is_dir_int != 0,
        item_name: row.get(5)?,
        src_rel_path: row.get(6)?,
        src_local_path: row.get(7)?,
        stash_dir_path: row.get(8)?,
        fingerprint_json: row.get(9)?,
        meta_count: meta_count_int.max(0) as usize,
        created_at: row.get(11)?,
        expires_at: row.get(12)?,
        claimed_by_drive_id: row.get(13)?,
        claimed_at: row.get(14)?,
    })
}

const SELECT_STASH_COLS: &str = "id, src_drive_id, src_task_id, file_id, is_dir, item_name,
    src_rel_path, src_local_path, stash_dir_path, fingerprint_json, meta_count,
    created_at, expires_at, claimed_by_drive_id, claimed_at";

impl BlockingReadDb {
    pub fn find_unclaimed_move_stash_by_file_id(
        &self,
        file_id: &str,
        now_ts: i64,
    ) -> Result<Option<CrossDriveMoveStashRecord>> {
        if file_id.trim().is_empty() {
            return Ok(None);
        }
        let conn = self.read_conn()?;
        let sql = format!(
            "SELECT {} FROM cross_drive_move_stash
             WHERE file_id = ?1 AND claimed_at IS NULL AND expires_at > ?2
             ORDER BY created_at DESC, rowid DESC LIMIT 1",
            SELECT_STASH_COLS
        );
        let rec = conn
            .query_row(&sql, params![file_id, now_ts], map_stash_row)
            .optional()?;
        Ok(rec)
    }

    pub fn list_unclaimed_move_stashes(
        &self,
        now_ts: i64,
    ) -> Result<Vec<CrossDriveMoveStashRecord>> {
        let conn = self.read_conn()?;
        let sql = format!(
            "SELECT {} FROM cross_drive_move_stash
             WHERE claimed_at IS NULL AND expires_at > ?1
             ORDER BY created_at DESC, rowid DESC LIMIT 256",
            SELECT_STASH_COLS
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![now_ts], map_stash_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn has_claimed_move_receipt(
        &self,
        src_drive_id: &str,
        src_task_id: &str,
        file_id: &str,
        min_ts: i64,
    ) -> Result<bool> {
        if file_id.trim().is_empty() {
            return Ok(false);
        }
        let conn = self.read_conn()?;
        let found: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM cross_drive_move_stash
                 WHERE src_drive_id = ?1
                   AND src_task_id = ?2
                   AND file_id = ?3
                   AND claimed_at IS NOT NULL
                   AND claimed_at >= ?4
                 LIMIT 1",
                params![src_drive_id, src_task_id, file_id, min_ts],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn list_expired_unclaimed_move_stashes(
        &self,
        now_ts: i64,
    ) -> Result<Vec<CrossDriveMoveStashRecord>> {
        let conn = self.read_conn()?;
        let sql = format!(
            "SELECT {} FROM cross_drive_move_stash
             WHERE claimed_at IS NULL AND expires_at <= ?1
             ORDER BY expires_at ASC, rowid ASC LIMIT 256",
            SELECT_STASH_COLS
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![now_ts], map_stash_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

impl BlockingWriteDb {
    pub fn insert_cross_drive_move_stash(&self, rec: &CrossDriveMoveStashRecord) -> Result<()> {
        self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO cross_drive_move_stash (
                    id, src_drive_id, src_task_id, file_id, is_dir, item_name,
                    src_rel_path, src_local_path, stash_dir_path, fingerprint_json,
                    meta_count, created_at, expires_at, claimed_by_drive_id, claimed_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    rec.id,
                    rec.src_drive_id,
                    rec.src_task_id,
                    rec.file_id,
                    i64::from(rec.is_dir),
                    rec.item_name,
                    rec.src_rel_path,
                    rec.src_local_path,
                    rec.stash_dir_path,
                    rec.fingerprint_json,
                    i64::try_from(rec.meta_count).unwrap_or(i64::MAX),
                    rec.created_at,
                    rec.expires_at,
                    rec.claimed_by_drive_id,
                    rec.claimed_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn mark_move_stash_claimed(
        &self,
        id: &str,
        claimed_by_drive_id: &str,
        claimed_at: i64,
    ) -> Result<bool> {
        self.with_immediate_tx(|tx| {
            let updated = tx.execute(
                "UPDATE cross_drive_move_stash
                 SET claimed_by_drive_id = ?2, claimed_at = ?3
                 WHERE id = ?1 AND claimed_at IS NULL",
                params![id, claimed_by_drive_id, claimed_at],
            )?;
            Ok(updated > 0)
        })
    }

    pub fn delete_move_stash_by_id(&self, id: &str) -> Result<()> {
        self.with_immediate_tx(|tx| {
            tx.execute(
                "DELETE FROM cross_drive_move_stash WHERE id = ?1",
                params![id],
            )?;
            Ok(())
        })
    }

    pub fn prune_old_claimed_move_stashes(&self, before_ts: i64) -> Result<usize> {
        self.with_immediate_tx(|tx| {
            let deleted = tx.execute(
                "DELETE FROM cross_drive_move_stash
                 WHERE claimed_at IS NOT NULL AND claimed_at < ?1",
                params![before_ts],
            )?;
            Ok(deleted)
        })
    }
}
