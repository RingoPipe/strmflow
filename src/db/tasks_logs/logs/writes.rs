use crate::db::BlockingWriteDb;
use crate::models::{MediaActivityRecord, SyncExecutionStats};
use anyhow::Result;
use chrono::Utc;
use rusqlite::params;

impl BlockingWriteDb {
    pub fn append_history(&self, stats: &SyncExecutionStats) -> Result<()> {
        let s = serde_json::to_string(stats)?;
        let created_at = Utc::now().to_rfc3339();
        self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
                params![created_at, stats.task_id, s],
            )?;
            tx.execute(
                "DELETE FROM sync_history WHERE id NOT IN (
                    SELECT id FROM sync_history ORDER BY id DESC LIMIT 500
                )",
                [],
            )?;
            Ok(())
        })
    }

    pub fn append_media_activities(&self, records: &[MediaActivityRecord]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        self.with_immediate_tx(|tx| {
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO media_activity (
                        created_at, task_id, task_name, action,
                        media_title, episode_label, file_name, rel_path,
                        file_size, meta_gc_count
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )?;
                for rec in records {
                    stmt.execute(params![
                        rec.created_at,
                        rec.task_id,
                        rec.task_name,
                        rec.action,
                        rec.media_title,
                        rec.episode_label,
                        rec.file_name,
                        rec.rel_path,
                        rec.file_size,
                        i64::try_from(rec.meta_gc_count).unwrap_or(i64::MAX),
                    ])?;
                }
            }
            tx.execute(
                "DELETE FROM media_activity WHERE id NOT IN (
                    SELECT id FROM media_activity ORDER BY id DESC LIMIT 600
                )",
                [],
            )?;
            Ok(())
        })
    }
}
