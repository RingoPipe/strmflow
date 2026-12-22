use super::{BlockingReadDb, BlockingWriteDb, Database};
use crate::models::*;
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WorkflowRecoveryReport {
    pub interrupted_runs: usize,
    pub updated_workflows: usize,
}

impl BlockingReadDb {
    pub fn list_workflows(&self) -> Result<Vec<WorkflowDefinition>> {
        let conn = self.read_conn()?;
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
        let conn = self.read_conn()?;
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
                        SELECT id FROM workflow_runs ORDER BY created_at DESC LIMIT 300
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
                super::deserialize_json_row_strict("workflows", &run.workflow_id, &raw_wf)?;
            tx.execute(
                "INSERT OR REPLACE INTO workflow_runs (id, workflow_id, created_at, json) VALUES (?1, ?2, ?3, ?4)",
                params![run.id, run.workflow_id, created_at, run_json],
            )?;
            tx.execute(
                "DELETE FROM workflow_runs WHERE id NOT IN (
                    SELECT id FROM workflow_runs ORDER BY created_at DESC LIMIT 300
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
                super::deserialize_json_row_strict("workflows", id, &raw_wf)?;
            let updated = f(existing);
            let wf_json = serde_json::to_string(&updated)?;
            tx.execute(
                "UPDATE workflows SET json = ?2 WHERE id = ?1",
                params![id, wf_json],
            )?;
            Ok(Some(updated))
        })
    }

    pub fn recover_interrupted_workflow_runs(&self) -> Result<WorkflowRecoveryReport> {
        self.with_immediate_tx(|tx| {
            let rows: Vec<(String, String)> = {
                let mut stmt = tx.prepare(
                    "SELECT id, json FROM workflow_runs ORDER BY created_at ASC, rowid ASC",
                )?;
                let mapped =
                    stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
                mapped.collect::<std::result::Result<Vec<_>, _>>()?
            };

            let mut report = WorkflowRecoveryReport::default();
            let mut latest_by_workflow: HashMap<String, WorkflowRunRecord> = HashMap::new();

            for (id, raw) in rows {
                let Some(mut rec) =
                    super::deserialize_json_row::<WorkflowRunRecord>("workflow_runs", &id, &raw)
                else {
                    continue;
                };
                if rec.status != "running" {
                    continue;
                }
                let success_cnt = rec
                    .node_runs
                    .iter()
                    .filter(|r| r.status == "success")
                    .count();
                let failed_cnt = rec
                    .node_runs
                    .iter()
                    .filter(|r| r.status == "failed")
                    .count();
                let skipped_cnt = rec
                    .node_runs
                    .iter()
                    .filter(|r| r.status == "skipped")
                    .count();
                rec.status = "interrupted".to_string();
                rec.summary = format!(
                    "服务重启中断（已记录节点：成功 {} / 失败 {} / 跳过 {}）",
                    success_cnt, failed_cnt, skipped_cnt
                );
                let updated_json = serde_json::to_string(&rec)?;
                tx.execute(
                    "UPDATE workflow_runs SET json = ?2 WHERE id = ?1",
                    params![rec.id, updated_json],
                )?;
                report.interrupted_runs += 1;
                latest_by_workflow.insert(rec.workflow_id.clone(), rec);
            }

            for (wf_id, rec) in latest_by_workflow {
                let latest_run_id: Option<String> = tx
                    .query_row(
                        "SELECT id FROM workflow_runs WHERE workflow_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
                        params![wf_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if latest_run_id.as_deref() != Some(rec.id.as_str()) {
                    continue;
                }
                let raw_wf: Option<String> = tx
                    .query_row(
                        "SELECT json FROM workflows WHERE id = ?1",
                        params![wf_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(raw_wf) = raw_wf else {
                    continue;
                };
                let Some(mut wf) =
                    super::deserialize_json_row::<WorkflowDefinition>("workflows", &wf_id, &raw_wf)
                else {
                    continue;
                };
                if wf.last_run_at.is_none_or(|ts| ts < rec.started_at) {
                    wf.last_run_at = Some(rec.started_at);
                }
                wf.last_status = format!("interrupted: {}", rec.summary);
                let wf_json = serde_json::to_string(&wf)?;
                tx.execute(
                    "UPDATE workflows SET json = ?2 WHERE id = ?1",
                    params![wf_id, wf_json],
                )?;
                report.updated_workflows += 1;
            }

            Ok(report)
        })
    }
}

impl BlockingReadDb {
    pub fn list_workflow_runs(
        &self,
        workflow_id: &str,
        limit: usize,
    ) -> Result<Vec<WorkflowRunRecord>> {
        let conn = self.read_conn()?;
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

    pub async fn checkpoint_workflow_run(
        &self,
        run: &WorkflowRunRecord,
        prune_history: bool,
    ) -> Result<bool> {
        let run = run.clone();
        self.run_blocking_write(move |db| db.checkpoint_workflow_run(&run, prune_history))
            .await
    }

    pub async fn delete_workflow_run(&self, run_id: &str) -> Result<()> {
        let run_id = run_id.to_string();
        self.run_blocking_write(move |db| db.delete_workflow_run(&run_id))
            .await
    }

    pub async fn finalize_workflow_run(
        &self,
        run: &WorkflowRunRecord,
        last_run_at: DateTime<Utc>,
        last_status: &str,
    ) -> Result<bool> {
        let run = run.clone();
        let last_status = last_status.to_string();
        self.run_blocking_write(move |db| db.finalize_workflow_run(&run, last_run_at, &last_status))
            .await
    }

    pub async fn update_workflow_atomic<F>(
        &self,
        id: &str,
        f: F,
    ) -> Result<Option<WorkflowDefinition>>
    where
        F: FnOnce(WorkflowDefinition) -> WorkflowDefinition + Send + 'static,
    {
        let id = id.to_string();
        self.run_blocking_write(move |db| db.update_workflow_atomic(&id, f))
            .await
    }

    pub async fn recover_interrupted_workflow_runs(&self) -> Result<WorkflowRecoveryReport> {
        self.run_blocking_write(|db| db.recover_interrupted_workflow_runs())
            .await
    }
}
