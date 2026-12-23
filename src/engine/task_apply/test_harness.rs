use super::super::incremental::PendingTaskDownstream;
use super::super::overlay::{IncrementalApplySnapshot, StagedTreeOverlay};
use super::super::pool::ResolvedReadPool;
use super::super::SyncCoordinator;
use super::state::{TaskApplyTestReq, TaskDeferredTransferCtx};
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::Result;
use std::sync::Arc;

impl SyncCoordinator {
    pub(in crate::engine) async fn apply_changes_to_task(
        &self,
        req: TaskApplyTestReq<'_>,
        overlay: &StagedTreeOverlay,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        let mut cached_read_pool: Option<ResolvedReadPool> = None;
        let overlay = Arc::new(overlay.clone());
        let (stats, pd, maybe_batch, uploaded_nodes) = self
            .apply_changes_to_task_with_pool(req, &overlay, &mut cached_read_pool)
            .await?;
        if maybe_batch.is_some() || !uploaded_nodes.is_empty() {
            self.db
                .run_blocking_write(move |db| {
                    if let Some(batch) = maybe_batch {
                        db.save_pending_approval(&batch)?;
                    }
                    for up_node in uploaded_nodes {
                        let _ = db.upsert_node(&up_node);
                    }
                    Ok(())
                })
                .await?;
        }
        Ok((stats, pd))
    }

    pub(in crate::engine) async fn apply_changes_to_task_with_pool(
        &self,
        req: TaskApplyTestReq<'_>,
        overlay: &Arc<StagedTreeOverlay>,
        cached_read_pool: &mut Option<ResolvedReadPool>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let drive_id_owned = req.drive.drive_id.clone();
        let changes_owned = req.changes.to_vec();
        let overlay_owned = Arc::clone(overlay);
        let apply_snapshot = self
            .db
            .run_blocking(move |bdb| {
                Ok(Self::build_incremental_apply_snapshot(
                    &bdb,
                    &drive_id_owned,
                    &changes_owned,
                    &overlay_owned,
                ))
            })
            .await?;
        self.apply_changes_to_task_with_pool_snapshot(
            req,
            &apply_snapshot,
            cached_read_pool,
            None,
            None,
        )
        .await
    }

    pub(in crate::engine) async fn apply_changes_to_task_with_pool_snapshot(
        &self,
        req: TaskApplyTestReq<'_>,
        apply_snapshot: &IncrementalApplySnapshot,
        cached_read_pool: &mut Option<ResolvedReadPool>,
        job_id: Option<&str>,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let planned = self
            .plan_task_local_changes_snapshot(
                req.task,
                req.drive,
                req.changes,
                apply_snapshot,
                req.mode_label,
                req.dry_run,
            )
            .await?;
        let (prepared, approval_batches, uploaded_nodes) = self
            .run_task_pre_commit_transfers(
                TaskDeferredTransferCtx {
                    task: req.task,
                    acc: req.acc,
                    drive: req.drive,
                    dry_run: req.dry_run,
                    lock_roots: None,
                    job_id,
                    task_ctrl,
                },
                planned,
                cached_read_pool,
            )
            .await?;
        let (stats, pending_downstream, actual_net_deletes, approval_telemetry) = self
            .apply_committed_task_local_changes(
                req.task,
                req.drive,
                req.cfg,
                req.dry_run,
                false,
                prepared,
            )
            .await?;
        if let Some(telemetry) = approval_telemetry {
            self.emit_deferred_approval_telemetry(&[telemetry]);
        }
        if !req.dry_run && actual_net_deletes > 0 {
            self.record_task_deletes(&req.task.id, actual_net_deletes)
                .await?;
        }
        Ok((
            stats,
            pending_downstream,
            approval_batches.into_iter().next(),
            uploaded_nodes,
        ))
    }
}
