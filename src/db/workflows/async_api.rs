use super::WorkflowRecoveryReport;
use crate::db::Database;
use crate::models::{WorkflowDefinition, WorkflowRunRecord};
use anyhow::Result;
use chrono::{DateTime, Utc};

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
