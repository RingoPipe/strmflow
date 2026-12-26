use crate::db::BlockingReadDb;
use crate::models::{WorkflowDefinition, WorkflowRunRecord};
use anyhow::Result;
use rusqlite::{params, OptionalExtension};

impl BlockingReadDb {
    pub fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>> {
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare("SELECT id, json FROM workflows ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(wf) =
                crate::db::deserialize_json_row::<WorkflowDefinition>("workflows", &id, &raw)
            {
                out.push(wf);
            }
        }
        Ok(out)
    }

    pub fn get_workflow(&self, id: &str) -> Result<Option<WorkflowDefinition>> {
        let conn = self.read_conn()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM workflows WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| crate::db::deserialize_json_row("workflows", id, &s)))
    }

    pub fn list_workflow_runs(
        &self,
        workflow_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRecord>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let conn = self.read_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, json FROM workflow_runs WHERE workflow_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![workflow_id, limit_i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(rec) =
                crate::db::deserialize_json_row::<WorkflowRunRecord>("workflow_runs", &id, &raw)
            {
                out.push(rec);
            }
        }
        Ok(out)
    }

    pub fn count_recent_failed_workflows(&self, hours: i64) -> Result<usize> {
        const MAX_LOOKBACK_HOURS: i64 = 24 * 365 * 100;
        let conn = self.read_conn()?;
        let clamped_hours = hours.clamp(1, MAX_LOOKBACK_HOURS);
        let cutoff = (chrono::Utc::now() - chrono::Duration::hours(clamped_hours)).to_rfc3339();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*)
             FROM workflow_runs
             WHERE created_at >= ?1
               AND json_valid(json)
               AND json_extract(json, '$.status') IN ('failed', 'partial')",
            params![cutoff],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }
}
