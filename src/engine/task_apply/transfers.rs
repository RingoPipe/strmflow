use super::super::full_sync::{PendingMetaDl, StagedMetaDownloadBatch, StagedMetaDownloadReq};
use super::super::pool::ResolvedReadPool;
use super::super::SyncCoordinator;
use super::state::{TaskDeferredTransferCtx, TaskLocalApplyOutput};
use crate::metadata_transfer::{
    MetaUploadItem, MetaUploadOptions, MetaWritePool, MetadataTransferPipeline,
};
use crate::models::*;
use anyhow::{bail, Result};
use std::path::PathBuf;
use std::sync::Arc;

/// Pre-commit deferred metadata transfers (run OUTSIDE `strm_dir_locks`):
/// downloads metadata into a temp staging directory and uploads queued metadata before CAS
/// commit without mutating final local target paths or SQLite `pending_approvals`.
pub(super) async fn run_task_pre_commit_transfers(
    coord: &SyncCoordinator,
    ctx: TaskDeferredTransferCtx<'_>,
    mut local_out: TaskLocalApplyOutput,
    cached_read_pool: &mut Option<ResolvedReadPool>,
) -> Result<(
    TaskLocalApplyOutput,
    Vec<PendingApprovalBatch>,
    Vec<CloudNode>,
)> {
    let pending_meta_dls = std::mem::take(&mut local_out.pending_meta_dls);
    local_out.staged_meta_downloads = stage_pending_meta_downloads(
        coord,
        &ctx,
        pending_meta_dls,
        cached_read_pool,
        &mut local_out.stats,
    )
    .await?;

    let pending_meta_ups = std::mem::take(&mut local_out.pending_meta_ups);
    let deferred_uploaded_nodes =
        match flush_pending_meta_uploads(coord, &ctx, pending_meta_ups, &mut local_out.stats).await
        {
            Ok(nodes) => nodes,
            Err(err) => {
                if let Some(mut batch) = local_out.staged_meta_downloads.take() {
                    batch.cleanup_async().await;
                }
                return Err(err);
            }
        };

    let mut approval_batches = Vec::new();
    if let Some(cb_batch) = local_out.deferred_pending_approval.take() {
        approval_batches.push(cb_batch);
    }

    let pending_oversized_meta = std::mem::take(&mut local_out.pending_oversized_meta);
    if let Some(oversized_batch) = coord
        .build_oversized_meta_approval_batch(ctx.task, pending_oversized_meta, ctx.dry_run)
        .await
    {
        if local_out.stats.pending_approval_id.is_none() {
            local_out.stats.pending_approval_id = Some(oversized_batch.id.clone());
        }
        local_out.oversized_meta_log = Some((
            oversized_batch.id.clone(),
            oversized_batch.oversized_meta_items.len(),
            oversized_batch.reason.clone(),
        ));
        approval_batches.push(oversized_batch);
    }

    Ok((local_out, approval_batches, deferred_uploaded_nodes))
}

async fn stage_pending_meta_downloads(
    coord: &SyncCoordinator,
    ctx: &TaskDeferredTransferCtx<'_>,
    pending_meta_dls: Vec<PendingMetaDl>,
    cached_read_pool: &mut Option<ResolvedReadPool>,
    stats: &mut SyncExecutionStats,
) -> Result<Option<StagedMetaDownloadBatch>> {
    if coord.is_shutting_down() || ctx.task_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
        bail!("任务已取消");
    }
    if pending_meta_dls.is_empty() {
        return Ok(None);
    }

    let read_pool = if let Some(ref pool) = *cached_read_pool {
        pool
    } else {
        let pool = if ctx.drive.is_openlist() {
            ResolvedReadPool {
                accounts: Arc::new(Vec::new()),
                pool_key: String::new(),
                strategy: PoolScheduleStrategy::RoundRobin,
                cooldown_base_secs: 60,
            }
        } else {
            coord
                .resolve_drive_read_pool_cached(ctx.drive, ctx.acc)
                .await
        };
        cached_read_pool.insert(pool)
    };
    let stage_parent = PathBuf::from(&ctx.task.strm_output_dir);
    let mut batch = coord
        .download_meta_to_stage(
            pending_meta_dls,
            StagedMetaDownloadReq {
                stage_parent: &stage_parent,
                lock_roots: ctx.lock_roots,
                drive_id: &ctx.drive.drive_id,
                drive: Some(ctx.drive),
                read_pool,
                num_threads: ctx.task.num_threads,
                meta_download_cap: ctx.task.meta_download_cap,
                job_id: ctx.job_id,
                task_ctrl: ctx.task_ctrl,
            },
        )
        .await;
    if batch.was_cancelled {
        batch.cleanup_async().await;
        bail!("任务已取消");
    }
    stats.errors.extend(std::mem::take(&mut batch.errors));
    Ok(Some(batch))
}

async fn flush_pending_meta_uploads(
    coord: &SyncCoordinator,
    ctx: &TaskDeferredTransferCtx<'_>,
    pending_meta_ups: Vec<MetaUploadItem>,
    stats: &mut SyncExecutionStats,
) -> Result<Vec<CloudNode>> {
    if coord.is_shutting_down() || ctx.task_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
        bail!("任务已取消");
    }
    if pending_meta_ups.is_empty() {
        return Ok(Vec::new());
    }
    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(ctx.drive, ctx.acc, None, false)
        .await;
    if w_accts.is_empty() {
        let warn_msg =
            "元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）".to_string();
        coord.emit_log(
            "WARN",
            "MetaUpload",
            format!("任务 '{}' {}", ctx.task.name, warn_msg),
        );
        stats.errors.push(warn_msg);
        return Ok(Vec::new());
    }
    let up_conc = SyncCoordinator::resolve_meta_upload_streams(
        ctx.task.meta_upload_streams,
        w_accts.len(),
        ctx.task.meta_upload_cap,
        pending_meta_ups.len(),
    );
    let write_pool = MetaWritePool {
        accounts: Arc::new(w_accts),
        pool_key: w_pkey,
        strategy: w_strat,
        cooldown_base_secs: w_cd,
    };
    let pipeline = MetadataTransferPipeline::new(coord.gdrive.clone(), coord.db.clone());
    let up_outcome = pipeline
        .upload_batch(
            pending_meta_ups,
            &write_pool,
            MetaUploadOptions {
                concurrency: up_conc,
                use_resumable: false,
                upsert_node_immediately: false,
                control: ctx.task_ctrl.cloned(),
            },
        )
        .await;

    let mut uploaded_nodes = Vec::with_capacity(up_outcome.uploaded_items.len());
    let mut self_upload_marks: Vec<(String, String)> =
        Vec::with_capacity(up_outcome.uploaded_items.len());
    for (_rel_s, up_node) in up_outcome.uploaded_items {
        stats.meta_uploaded += 1;
        self_upload_marks.push((up_node.id.clone(), up_node.md5_checksum.clone()));
        uploaded_nodes.push(up_node);
    }
    for (_rel, err) in up_outcome.errors {
        stats.errors.push(err);
    }
    if !self_upload_marks.is_empty() {
        if let Err(err) = coord
            .db
            .run_blocking_write(move |db| {
                for (fid, md5) in &self_upload_marks {
                    if let Err(e) = db.record_self_upload(fid, md5) {
                        tracing::warn!(
                            file_id = %fid,
                            error = %e,
                            "Failed to record self-upload fingerprint"
                        );
                    }
                }
                Ok(())
            })
            .await
        {
            tracing::warn!(
                error = %err,
                "Failed to persist self-upload fingerprints batch"
            );
        }
    }
    if up_outcome.was_cancelled {
        bail!("任务已取消");
    }
    Ok(uploaded_nodes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::task_apply::state::{
        PrevalidatedStrmCreates, TaskApplyPlan, TaskApplyRules,
    };
    use crate::engine::task_apply::test_harness::{
        make_test_account, make_test_coord, make_test_drive, make_test_task,
    };
    use crate::job_control::JobControl;
    use chrono::Utc;
    use std::time::Instant;
    use tempfile::TempDir;

    fn make_local_out(task: &SyncTask) -> TaskLocalApplyOutput {
        TaskLocalApplyOutput {
            stats: SyncExecutionStats::default(),
            plan: TaskApplyPlan::default(),
            rules: TaskApplyRules::from_task(task),
            prevalidated_strms: PrevalidatedStrmCreates::default(),
            candidate_events: Vec::new(),
            pending_meta_dls: Vec::new(),
            pending_meta_ups: Vec::new(),
            pending_oversized_meta: Vec::new(),
            staged_meta_downloads: None,
            deferred_pending_approval: None,
            triggered_cb_log: None,
            oversized_meta_log: None,
            strms_applied_pre_commit: false,
            t0: Instant::now(),
        }
    }

    #[tokio::test]
    async fn run_task_pre_commit_transfers_aborts_immediately_when_cancelled() {
        let tmp = TempDir::new().unwrap();
        let (_db, coord) = make_test_coord(&tmp.path().join("tr_cancel.db"));
        let drive = make_test_drive("drv_c", "acc_c", "Movies");
        let acc = make_test_account("acc_c", true);
        let task = make_test_task("t_c", "CancelTask", &drive.drive_id, tmp.path());
        let ctrl = Arc::new(JobControl::new());
        ctrl.cancel();

        let mut cached_pool = None;
        let res = coord
            .run_task_pre_commit_transfers(
                TaskDeferredTransferCtx {
                    task: &task,
                    acc: &acc,
                    drive: &drive,
                    dry_run: false,
                    lock_roots: None,
                    job_id: None,
                    task_ctrl: Some(&ctrl),
                },
                make_local_out(&task),
                &mut cached_pool,
            )
            .await;
        assert!(res.is_err());
        assert!(res.err().unwrap().to_string().contains("任务已取消"));

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn run_task_pre_commit_transfers_handles_oversized_approval_and_readonly_upload_skip() {
        let tmp = TempDir::new().unwrap();
        let (_db, coord) = make_test_coord(&tmp.path().join("tr_oversized.db"));
        let drive = make_test_drive("drv_o", "acc_ro", "Movies");
        let acc = make_test_account("acc_ro", true);
        let mut task = make_test_task("t_o", "OversizedTask", &drive.drive_id, tmp.path());
        task.oversized_meta_approval_enabled = true;
        task.max_meta_size_mb = 10;

        let mut local_out = make_local_out(&task);
        local_out.deferred_pending_approval = Some(PendingApprovalBatch {
            id: "cb_existing_id".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            created_at: Utc::now(),
            reason: "cb".into(),
            breaker_meta: None,
            delete_strm_paths: vec![],
            delete_folder_paths: vec![],
            delete_meta_paths: vec![],
            oversized_meta_items: vec![],
            media_migration_items: vec![],
        });
        local_out.stats.pending_approval_id = Some("cb_existing_id".into());
        local_out
            .pending_oversized_meta
            .push(PendingOversizedMetaItem {
                item_key: "f_big".into(),
                file_id: "f_big".into(),
                drive_id: drive.drive_id.clone(),
                rel_path: "big.nfo".into(),
                full_cloud_path: "/Movies/big.nfo".into(),
                dst_path: tmp.path().join("big.nfo").to_string_lossy().to_string(),
                local_mount_root: String::new(),
                use_local_mount: false,
                file_size: 20 * 1024 * 1024,
                limit_mb: 10,
            });
        local_out.pending_meta_ups.push(MetaUploadItem {
            src: tmp.path().join("local.nfo"),
            rel_path: "local.nfo".into(),
            parent_id: "drv_o".into(),
            existing_file_id: None,
            file_name: "local.nfo".into(),
            drive_id: drive.drive_id.clone(),
            preloaded_bytes: Some(b"<movie/>".to_vec()),
        });

        let mut cached_pool = None;
        let (out, batches, uploaded) = coord
            .run_task_pre_commit_transfers(
                TaskDeferredTransferCtx {
                    task: &task,
                    acc: &acc,
                    drive: &drive,
                    dry_run: false,
                    lock_roots: None,
                    job_id: None,
                    task_ctrl: None,
                },
                local_out,
                &mut cached_pool,
            )
            .await
            .unwrap();

        assert!(uploaded.is_empty());
        assert!(out
            .stats
            .errors
            .iter()
            .any(|e| e.contains("元数据回传跳过")));
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].kind, ApprovalBatchKind::DeleteCircuitBreaker);
        assert_eq!(batches[1].kind, ApprovalBatchKind::OversizedMeta);
        // Existing CB pending_approval_id must not be overwritten by oversized batch ID.
        assert_eq!(
            out.stats.pending_approval_id.as_deref(),
            Some("cb_existing_id")
        );
        assert!(out.oversized_meta_log.is_some());

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn run_task_pre_commit_transfers_aborts_on_coordinator_shutdown() {
        let tmp = TempDir::new().unwrap();
        let (_db, coord, shutdown_tx) = super::super::test_harness::make_test_coord_with_shutdown(
            &tmp.path().join("tr_shutdown.db"),
        );
        let drive = make_test_drive("drv_sd", "acc_sd", "Movies");
        let acc = make_test_account("acc_sd", false);
        let task = make_test_task("t_sd", "ShutdownTask", &drive.drive_id, tmp.path());

        let _ = shutdown_tx.send(true);
        let mut cached_pool = None;
        let err = coord
            .run_task_pre_commit_transfers(
                TaskDeferredTransferCtx {
                    task: &task,
                    acc: &acc,
                    drive: &drive,
                    dry_run: false,
                    lock_roots: None,
                    job_id: None,
                    task_ctrl: None,
                },
                make_local_out(&task),
                &mut cached_pool,
            )
            .await
            .err()
            .expect("coordinator shutdown must cancel pre-commit transfers");
        assert!(err.to_string().contains("任务已取消"));

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn run_task_pre_commit_transfers_cleans_staged_downloads_on_cleanup_and_cancel() {
        let tmp = TempDir::new().unwrap();
        let stage_dir = tmp.path().join(".strmflow_stage_test");
        std::fs::create_dir_all(&stage_dir).unwrap();
        std::fs::write(stage_dir.join("poster.jpg"), b"jpg").unwrap();

        let task = make_test_task("t_cln", "CleanupTask", "drv_cln", tmp.path());
        let mut local_out = make_local_out(&task);
        local_out.staged_meta_downloads = Some(StagedMetaDownloadBatch::new_for_test(
            stage_dir.clone(),
            Vec::new(),
        ));
        assert!(stage_dir.exists());

        local_out.cleanup_staged_downloads_async().await;
        assert!(!stage_dir.exists());
        assert!(local_out.staged_meta_downloads.is_none());
    }
}
