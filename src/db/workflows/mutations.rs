use crate::db::BlockingWriteDb;
use crate::models::{WorkflowDefinition, WorkflowRunRecord};
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};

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
                    SELECT id FROM workflow_runs ORDER BY created_at DESC, rowid DESC LIMIT 300
                )",
                [],
            )?;
            Ok(())
        })
    }

    pub fn checkpoint_workflow_run(
        &self,
        run: &WorkflowRunRecord,
        prune_history: bool,
    ) -> Result<bool> {
        let s = serde_json::to_string(run)?;
        let created_at = run.started_at.to_rfc3339();
        self.with_immediate_tx(|tx| {
            let parent_exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM workflows WHERE id = ?1",
                    params![run.workflow_id],
                    |r| r.get(0),
                )
                .optional()?;
            if parent_exists.is_none() {
                return Ok(false);
            }
            tx.execute(
                "INSERT OR REPLACE INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
                params![run.id, run.workflow_id, created_at, s],
            )?;
            if prune_history {
                tx.execute(
                    "DELETE FROM workflow_runs WHERE id NOT IN (
                        SELECT id FROM workflow_runs ORDER BY created_at DESC, rowid DESC LIMIT 300
                    )",
                    [],
                )?;
            }
            Ok(true)
        })
    }

    pub fn delete_workflow_run(&self, run_id: &str) -> Result<()> {
        self.with_immediate_tx(|tx| {
            tx.execute("DELETE FROM workflow_runs WHERE id = ?1", params![run_id])?;
            Ok(())
        })
    }

    pub fn finalize_workflow_run(
        &self,
        run: &WorkflowRunRecord,
        last_run_at: DateTime<Utc>,
        last_status: &str,
    ) -> Result<bool> {
        let run_json = serde_json::to_string(run)?;
        let created_at = run.started_at.to_rfc3339();
        self.with_immediate_tx(|tx| {
            let raw_wf: Option<String> = tx
                .query_row(
                    "SELECT json FROM workflows WHERE id = ?1",
                    params![run.workflow_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(raw_wf) = raw_wf else {
                tx.execute("DELETE FROM workflow_runs WHERE id = ?1", params![run.id])?;
                return Ok(false);
            };
            let mut saved_wf: WorkflowDefinition =
                crate::db::deserialize_json_row_strict("workflows", &run.workflow_id, &raw_wf)?;
            tx.execute(
                "INSERT OR REPLACE INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
                params![run.id, run.workflow_id, created_at, run_json],
            )?;
            tx.execute(
                "DELETE FROM workflow_runs WHERE id NOT IN (
                    SELECT id FROM workflow_runs ORDER BY created_at DESC, rowid DESC LIMIT 300
                )",
                [],
            )?;
            saved_wf.last_run_at = Some(last_run_at);
            saved_wf.last_status = last_status.to_string();
            let wf_json = serde_json::to_string(&saved_wf)?;
            tx.execute(
                "UPDATE workflows SET json = ?2 WHERE id = ?1",
                params![run.workflow_id, wf_json],
            )?;
            Ok(true)
        })
    }

    pub fn update_workflow_atomic<F>(&self, id: &str, f: F) -> Result<Option<WorkflowDefinition>>
    where
        F: FnOnce(WorkflowDefinition) -> WorkflowDefinition,
    {
        self.with_immediate_tx(|tx| {
            let raw_wf: Option<String> = tx
                .query_row(
                    "SELECT json FROM workflows WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(raw_wf) = raw_wf else {
                return Ok(None);
            };
            let existing: WorkflowDefinition =
                crate::db::deserialize_json_row_strict("workflows", id, &raw_wf)?;
            let updated = f(existing);
            let wf_json = serde_json::to_string(&updated)?;
            tx.execute(
                "UPDATE workflows SET json = ?2 WHERE id = ?1",
                params![id, wf_json],
            )?;
            Ok(Some(updated))
        })
    }
}
