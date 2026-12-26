use crate::engine::SyncCoordinator;
use crate::models::{SyncExecutionStats, SyncTask};
use anyhow::Result;

pub(in super::super) async fn persist_incremental_task_updates(
    coord: &SyncCoordinator,
    task_updates: Vec<(SyncTask, SyncExecutionStats)>,
    skip_history: bool,
) -> Result<()> {
    if task_updates.is_empty() {
        return Ok(());
    }
    coord
        .db
        .run_blocking_write(move |db| {
            for (task, rep) in &task_updates {
                if let Err(err) =
                    db.update_task_run_status(&task.id, task.last_run_at, &task.last_status)
                {
                    tracing::warn!(
                        task_id = %task.id,
                        error = %err,
                        "Failed to update incremental task run status"
                    );
                }
                if !skip_history {
                    if let Err(err) = db.append_history(rep) {
                        tracing::warn!(
                            task_id = %task.id,
                            error = %err,
                            "Failed to append incremental sync history"
                        );
                    }
                }
            }
            Ok(())
        })
        .await
}
