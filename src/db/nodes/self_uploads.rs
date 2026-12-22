use super::UPSERT_GD_NODE_SQL;
use crate::db::{BlockingReadDb, BlockingWriteDb, SQLITE_IN_CHUNK_SIZE};
use crate::models::CloudNode;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use std::collections::{HashMap, HashSet};

pub const DEFAULT_SELF_UPLOAD_TTL_SECS: i64 = 7 * 24 * 3600;

impl BlockingWriteDb {
    pub fn record_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO self_uploads (file_id, md5_checksum, uploaded_at)
             VALUES (?1, ?2, ?3)",
            params![file_id, md5_checksum, Utc::now().timestamp()],
        )?;
        Ok(())
    }

    pub fn record_self_uploads_and_upsert_nodes(&self, nodes: &[CloudNode]) -> Result<()> {
        if nodes.is_empty() {
            return Ok(());
        }
        let uploaded_at = Utc::now().timestamp();
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut self_up_stmt = tx.prepare(
                "INSERT OR REPLACE INTO self_uploads (file_id, md5_checksum, uploaded_at)
                 VALUES (?1, ?2, ?3)",
            )?;
            let mut upsert_stmt = tx.prepare(UPSERT_GD_NODE_SQL)?;
            for n in nodes {
                self_up_stmt.execute(params![n.id, n.md5_checksum, uploaded_at])?;
                upsert_stmt.execute(params![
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
        tx.commit()?;
        Ok(())
    }

    pub fn prune_expired_self_uploads(&self, ttl_secs: i64) -> Result<usize> {
        let cutoff_ts = Utc::now().timestamp().saturating_sub(ttl_secs.max(0));
        let conn = self.lock_writer();
        let deleted = conn.execute(
            "DELETE FROM self_uploads WHERE uploaded_at < ?1",
            params![cutoff_ts],
        )?;
        Ok(deleted)
    }
}

impl BlockingReadDb {
    pub fn is_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<bool> {
        let conn = self.read_conn()?;
        let stored: Option<String> = conn
            .query_row(
                "SELECT md5_checksum FROM self_uploads WHERE file_id = ?1",
                params![file_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(stored
            .map(|m| m == md5_checksum || md5_checksum.is_empty())
            .unwrap_or(false))
    }

    /// Batch-loads stored MD5 checksums from `self_uploads` for the given `file_ids`
    /// using chunked `IN (...)` queries (`<= 500` IDs per query).
    pub fn get_self_upload_md5s_batch(&self, file_ids: &[&str]) -> Result<HashMap<String, String>> {
        let mut unique_ids: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for &id in file_ids {
            if !id.is_empty() && seen.insert(id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let conn = self.read_conn()?;
        let mut out = HashMap::new();
        for chunk in unique_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{}", i))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT file_id, md5_checksum FROM self_uploads WHERE file_id IN ({})",
                placeholders
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter().copied()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (fid, md5) = row?;
                out.insert(fid, md5);
            }
        }
        Ok(out)
    }

    pub fn is_self_upload_match(
        stored_md5s: &HashMap<String, String>,
        file_id: &str,
        md5_checksum: &str,
    ) -> bool {
        stored_md5s
            .get(file_id)
            .map(|m| m == md5_checksum || md5_checksum.is_empty())
            .unwrap_or(false)
    }
}
