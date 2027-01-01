use super::WorkflowRecoveryReport;
use crate::db::BlockingWriteDb;
use crate::models::{WorkflowDefinition, WorkflowRunRecord};
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;

impl BlockingWriteDb {
    pub fn recover_interrupted_workflow_runs(&self) -> Result<WorkflowRecoveryReport> {
        self.with_immediate_tx(|tx| {
            let rows: Vec<(String, String, String)> = {
                let mut stmt = tx.prepare(
                    "SELECT id, workflow_id, json FROM workflow_runs ORDER BY created_at ASC, rowid ASC",
                )?;
                let mapped = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?;
                mapped.collect::<std::result::Result<Vec<_>, _>>()?
            };

            let mut report = WorkflowRecoveryReport::default();
            let mut latest_by_workflow: HashMap<String, WorkflowRunRecord> = HashMap::new();

            for (id, sql_workflow_id, raw) in rows {
                let Some(mut rec) =
                    crate::db::deserialize_json_row::<WorkflowRunRecord>("workflow_runs", &id, &raw)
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
                rec.id = id.clone();
                if !sql_workflow_id.is_empty() {
                    rec.workflow_id = sql_workflow_id;
                }
                rec.status = "interrupted".to_string();
                rec.summary = format!(
                    "服务重启中断（已记录节点：成功 {} / 失败 {} / 跳过 {}）",
                    success_cnt, failed_cnt, skipped_cnt
                );
                let updated_json = serde_json::to_string(&rec)?;
                tx.execute(
                    "UPDATE workflow_runs SET json = ?2 WHERE id = ?1",
                    params![id, updated_json],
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
                let Some(mut wf) = crate::db::deserialize_json_row::<WorkflowDefinition>(
                    "workflows",
                    &wf_id,
                    &raw_wf,
                ) else {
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
