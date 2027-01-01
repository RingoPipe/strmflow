use super::{build_in_placeholders, UPSERT_GD_NODE_SQL};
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
        let mut stmt = conn.prepare_cached(
            "INSERT OR REPLACE INTO self_uploads (file_id, md5_checksum, uploaded_at)
             VALUES (?1, ?2, ?3)",
        )?;
        stmt.execute(params![file_id, md5_checksum, Utc::now().timestamp()])?;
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
            let mut self_up_stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO self_uploads (file_id, md5_checksum, uploaded_at)
                 VALUES (?1, ?2, ?3)",
            )?;
            let mut upsert_stmt = tx.prepare_cached(UPSERT_GD_NODE_SQL)?;
            for n in nodes {
                self_up_stmt.execute(params![n.id, n.md5_checksum, uploaded_at])?;
                upsert_stmt.execute(params![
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
        }
        tx.commit()?;
        Ok(())
    }

    pub fn prune_expired_self_uploads(&self, ttl_secs: i64) -> Result<usize> {
        let cutoff_ts = Utc::now().timestamp().saturating_sub(ttl_secs.max(0));
        let conn = self.lock_writer();
        let mut stmt = conn.prepare_cached("DELETE FROM self_uploads WHERE uploaded_at < ?1")?;
        let deleted = stmt.execute(params![cutoff_ts])?;
        Ok(deleted)
    }
}

impl BlockingReadDb {
    pub fn is_self_upload(&self, file_id: &str, md5_checksum: &str) -> Result<bool> {
        if file_id.is_empty() {
            return Ok(false);
        }
        let conn = self.read_conn()?;
        let mut stmt =
            conn.prepare_cached("SELECT md5_checksum FROM self_uploads WHERE file_id = ?1")?;
        let stored: Option<String> = stmt.query_row(params![file_id], |r| r.get(0)).optional()?;
        Ok(stored.is_some_and(|m| m == md5_checksum || md5_checksum.is_empty()))
    }

    /// Batch-loads stored MD5 checksums from `self_uploads` for the given `file_ids`
    /// using chunked `IN (...)` queries (`<= 500` IDs per query).
    pub fn get_self_upload_md5s_batch(&self, file_ids: &[&str]) -> Result<HashMap<String, String>> {
        let mut unique_ids: Vec<&str> = Vec::with_capacity(file_ids.len());
        let mut seen: HashSet<&str> = HashSet::with_capacity(file_ids.len());
        for &id in file_ids {
            if !id.is_empty() && seen.insert(id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let conn = self.read_conn()?;
        let mut out = HashMap::with_capacity(unique_ids.len());
        for chunk in unique_ids.chunks(SQLITE_IN_CHUNK_SIZE) {
            let placeholders = build_in_placeholders(1, chunk.len());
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
            .is_some_and(|m| m == md5_checksum || md5_checksum.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::{sample_drive, sample_node};
    use crate::db::Database;
    use tempfile::TempDir;

    #[test]
    fn self_uploads_batch_upsert_lookup_and_negative_ttl_clamp() {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::open(&tmp.path().join("self_uploads.db")).expect("open db");
        let drive = sample_drive("drv_su", "SelfUpDrive");
        db.blocking().upsert_drive(&drive).expect("upsert drive");

        // Empty batch is a no-op.
        db.blocking()
            .record_self_uploads_and_upsert_nodes(&[])
            .expect("empty batch");

        let mut n1 = sample_node("su_1", "drv_su", "drv_su", "a.mkv", false);
        n1.md5_checksum = "md5_a".to_string();
        let mut n2 = sample_node("su_2", "drv_su", "drv_su", "b.mkv", false);
        n2.md5_checksum = "md5_b".to_string();
        db.blocking()
            .record_self_uploads_and_upsert_nodes(&[n1, n2])
            .expect("batch upsert");

        let read = db.blocking();
        assert!(read
            .get_self_upload_md5s_batch(&["", ""])
            .expect("blank ids")
            .is_empty());
        let map = read
            .get_self_upload_md5s_batch(&["su_1", "su_1", "", "su_2", "missing"])
            .expect("dedup batch lookup");
        assert_eq!(map.len(), 2);
        assert!(BlockingReadDb::is_self_upload_match(&map, "su_1", "md5_a"));
        assert!(BlockingReadDb::is_self_upload_match(&map, "su_1", ""));
        assert!(!BlockingReadDb::is_self_upload_match(&map, "su_1", "wrong"));
        assert!(!BlockingReadDb::is_self_upload_match(&map, "missing", ""));

        // Positive TTL retains freshly inserted rows with a generous margin.
        let retained_pruned = db
            .blocking()
            .prune_expired_self_uploads(60)
            .expect("positive ttl retain");
        assert_eq!(retained_pruned, 0);

        // Negative TTL clamps to 0 (cutoff = now): prunes past rows while keeping future rows
        // that an unclamped negative TTL (now + 3600) would have deleted.
        let now = Utc::now().timestamp();
        {
            let conn = db.lock_writer_raw();
            conn.execute(
                "UPDATE self_uploads SET uploaded_at = ?1 WHERE file_id = 'su_1'",
                params![now - 60],
            )
            .expect("set past uploaded_at");
            conn.execute(
                "UPDATE self_uploads SET uploaded_at = ?1 WHERE file_id = 'su_2'",
                params![now + 60],
            )
            .expect("set future uploaded_at");
        }
        let pruned = db
            .blocking()
            .prune_expired_self_uploads(-3600)
            .expect("negative ttl clamp");
        assert_eq!(pruned, 1);
        assert!(!read.is_self_upload("su_1", "md5_a").expect("su_1 pruned"));
        assert!(read.is_self_upload("su_2", "md5_b").expect("su_2 retained"));
    }
}
