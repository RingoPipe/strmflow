use crate::db::BlockingReadDb;
use crate::models::PendingApprovalBatch;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;

impl BlockingReadDb {
    pub fn list_pending_approvals(&self) -> Result<Vec<PendingApprovalBatch>> {
        let conn = self.read_conn()?;
        let mut stmt =
            conn.prepare("SELECT id, json FROM pending_approvals ORDER BY rowid DESC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(b) = crate::db::deserialize_json_row::<PendingApprovalBatch>(
                "pending_approvals",
                &id,
                &raw,
            ) {
                out.push(b);
            }
        }
        Ok(out)
    }

    pub fn get_pending_approval(&self, id: &str) -> Result<Option<PendingApprovalBatch>> {
        let conn = self.read_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM pending_approvals WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| crate::db::deserialize_json_row("pending_approvals", id, &s)))
    }

    pub fn list_ignored_oversized_meta(&self, task_id: &str) -> Result<HashMap<String, i64>> {
        let conn = self.read_conn()?;
        let mut stmt = conn
            .prepare("SELECT item_key, file_size FROM ignored_oversized_meta WHERE task_id = ?1")?;
        let rows = stmt.query_map(params![task_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (k, sz) = row?;
            out.insert(k, sz);
        }
        Ok(out)
    }
}
