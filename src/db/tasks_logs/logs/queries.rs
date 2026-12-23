use super::helpers::map_media_activity_row;
use crate::db::BlockingReadDb;
use crate::models::{MediaActivityRecord, SyncExecutionStats};
use anyhow::Result;
use rusqlite::params;

impl BlockingReadDb {
    pub fn list_history(&self, limit: usize) -> Result<Vec<(String, SyncExecutionStats)>> {
        let conn = self.read_conn()?;
        let mut stmt = conn
            .prepare("SELECT id, created_at, json FROM sync_history ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, ts, js) = r?;
            let id_str = id.to_string();
            if let Some(st) =
                crate::db::deserialize_json_row::<SyncExecutionStats>("sync_history", &id_str, &js)
            {
                out.push((ts, st));
            }
        }
        Ok(out)
    }

    pub fn list_media_activities(
        &self,
        actions: &[&str],
        limit: usize,
    ) -> Result<Vec<MediaActivityRecord>> {
        if actions.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = actions.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, created_at, task_id, task_name, action,
                    media_title, episode_label, file_name, rel_path,
                    file_size, meta_gc_count
             FROM media_activity
             WHERE action IN ({})
             ORDER BY id DESC LIMIT ?",
            placeholders
        );
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(&sql)?;
        let mut param_vals: Vec<rusqlite::types::Value> = actions
            .iter()
            .map(|a| rusqlite::types::Value::Text((*a).to_string()))
            .collect();
        param_vals.push(rusqlite::types::Value::Integer(limit as i64));
        let rows = stmt.query_map(
            rusqlite::params_from_iter(param_vals),
            map_media_activity_row,
        )?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}
