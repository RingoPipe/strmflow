use super::{BlockingReadDb, BlockingWriteDb, Database};
use crate::models::*;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};

impl BlockingReadDb {
    pub fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare("SELECT id, json FROM workflows ORDER BY rowid ASC")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(wf) =
                super::deserialize_json_row::<WorkflowDefinition>("workflows", &id, &raw)
            {
                out.push(wf);
            }
        }
        Ok(out)
    }

    pub fn get_workflow(&self, id: &str) -> Result<Option<WorkflowDefinition>> {
        let conn = self.read_conn();
        let raw: Option<String> = conn
            .query_row(
                "SELECT json FROM workflows WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| super::deserialize_json_row("workflows", id, &s)))
    }
}

impl BlockingWriteDb {
    pub fn upsert_workflow(&self, wf: &WorkflowDefinition) -> Result<()> {
        let s = serde_json::to_string(wf)?;
        let conn = self.lock_writer();
        conn.execute(
            "INSERT OR REPLACE INTO workflows (id, json) VALUES (?1, ?2)",
            params![wf.id, s],
        )?;
        Ok(())
    }

    pub fn delete_workflow(&self, id: &str) -> Result<()> {
        self.with_immediate_tx(|tx| {
            tx.execute(
                "DELETE FROM workflow_runs WHERE workflow_id = ?1",
                params![id],
            )?;
            tx.execute("DELETE FROM workflows WHERE id = ?1", params![id])?;
            Ok(())
        })
    }

    pub fn append_workflow_run(&self, run: &WorkflowRunRecord) -> Result<()> {
        let s = serde_json::to_string(run)?;
        let created_at = run.started_at.to_rfc3339();
        self.with_immediate_tx(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
                params![run.id, run.workflow_id, created_at, s],
            )?;
            tx.execute(
                "DELETE FROM workflow_runs WHERE id NOT IN (
                    SELECT id FROM workflow_runs ORDER BY created_at DESC LIMIT 300
                )",
                [],
            )?;
            Ok(())
        })
    }
}

impl BlockingReadDb {
    pub fn list_workflow_runs(
        &self,
        workflow_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRecord>> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare(
            "SELECT id, json FROM workflow_runs WHERE workflow_id = ?1 ORDER BY created_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![workflow_id, limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, raw) = r?;
            if let Some(rec) =
                super::deserialize_json_row::<WorkflowRunRecord>("workflow_runs", &id, &raw)
            {
                out.push(rec);
            }
        }
        Ok(out)
    }
}

#[allow(dead_code)]
impl Database {
    pub async fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>> {
        self.run_blocking(|db| db.list_workflows()).await
    }

    pub async fn get_workflow(&self, id: &str) -> Result<Option<WorkflowDefinition>> {
        let id = id.to_string();
        self.run_blocking(move |db| db.get_workflow(&id)).await
    }

    pub async fn upsert_workflow(&self, wf: &WorkflowDefinition) -> Result<()> {
        let wf = wf.clone();
        self.run_blocking_write(move |db| db.upsert_workflow(&wf))
            .await
    }

    pub async fn delete_workflow(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.delete_workflow(&id))
            .await
    }

    #[allow(dead_code)]
    pub async fn append_workflow_run(&self, run: &WorkflowRunRecord) -> Result<()> {
        let run = run.clone();
        self.run_blocking_write(move |db| db.append_workflow_run(&run))
            .await
    }

    pub async fn list_workflow_runs(
        &self,
        workflow_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRecord>> {
        let workflow_id = workflow_id.to_string();
        self.run_blocking(move |db| db.list_workflow_runs(&workflow_id, limit))
            .await
    }
}
