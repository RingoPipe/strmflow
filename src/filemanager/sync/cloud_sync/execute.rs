use super::super::cloud_plan::{plan_strm_and_metadata_ops, SyncPlanInput};
use super::super::cloud_transfer::{
    emit_sync_notifications, run_pooled_meta_downloads, run_pooled_meta_uploads,
    SyncTransferContext,
};
use super::prepare::{collect_sync_candidates, load_sync_context, validate_sync_local_dirs};
use super::reconcile::reconcile_uploaded_metadata;
use super::task_config::resolve_sync_task_and_paths;
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{run_blocking_fs, BlockingFsTier};
use crate::filemanager::security::collect_allowed_local_roots;
use crate::filemanager::types::{FmSyncSelectedReq, FmSyncSelectedResp};
use crate::metadata_transfer::{MetaWritePool, MetadataTransferPipeline};
use anyhow::Result;
use std::sync::Arc;

pub async fn sync_selected_from_cloud(
    coord: &SyncCoordinator,
    req: &FmSyncSelectedReq,
) -> Result<FmSyncSelectedResp> {
    let (drive, acc, maybe_task, first_node_path) = load_sync_context(coord, req).await?;
    let cfg = coord.db.load_config()?;
    let (mut base_task, out_root_raw, monitor_prefix) =
        resolve_sync_task_and_paths(&drive, &cfg, maybe_task, &first_node_path, req)?;

    let allowed_roots = Arc::new(collect_allowed_local_roots(coord).await?);
    let out_root = validate_sync_local_dirs(
        coord,
        Arc::clone(&allowed_roots),
        out_root_raw.clone(),
        &mut base_task,
    )
    .await?;

    let (candidates, rclone_hints) = collect_sync_candidates(coord, &drive, req).await?;
    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(&drive, &acc, None, false)
        .await;
    let write_pool = MetaWritePool {
        accounts: Arc::new(w_accts),
        pool_key: w_pkey,
        strategy: w_strat,
        cooldown_base_secs: w_cd,
    };

    let shutdown_guard = coord.shutdown_linked_control();
    let shutdown_ctrl = shutdown_guard.control_arc();
    if shutdown_ctrl.is_cancelled() {
        anyhow::bail!("服务正在关闭，已取消文件管理同步");
    }

    let fs_guard = if !req.dry_run {
        let mut lock_dirs = vec![out_root_raw.clone()];
        if !crate::path_utils::path_eq(&out_root_raw, &out_root) {
            lock_dirs.push(out_root.clone());
        }
        let guard = coord
            .lock_for_strm_dirs_cancellable(&lock_dirs, Some(shutdown_ctrl.as_ref()))
            .await?;
        let out_root_mkdir = out_root.clone();
        run_blocking_fs(
            coord,
            BlockingFsTier::Interactive,
            "创建同步输出目录",
            move || -> Result<()> {
                crate::path_utils::create_dir_all_inheriting_perms(&out_root_mkdir)?;
                Ok(())
            },
        )
        .await?;
        Some(guard)
    } else {
        None
    };

    let mut plan = plan_strm_and_metadata_ops(SyncPlanInput {
        coord: coord.clone(),
        allowed_roots: Arc::clone(&allowed_roots),
        out_root: out_root.clone(),
        base_task: base_task.clone(),
        drive_name: drive.drive_name.clone(),
        monitor_prefix,
        has_writable_account: !write_pool.accounts.is_empty(),
        dry_run: req.dry_run,
        candidates,
    })
    .await?;

    let transfer_pipeline = MetadataTransferPipeline::new(coord.gdrive.clone(), coord.db.clone());
    let transfer_ctx = SyncTransferContext {
        coord,
        pipeline: &transfer_pipeline,
        drive: &drive,
        acc: &acc,
        base_task: &base_task,
    };
    if !req.dry_run && !plan.pending_dls.is_empty() && !shutdown_ctrl.is_cancelled() {
        run_pooled_meta_downloads(
            &transfer_ctx,
            req,
            Arc::clone(&allowed_roots),
            plan.pending_dls,
            &mut plan.out,
            &mut plan.events,
        )
        .await;
    }
    // Release directory locks as soon as local writes finish so reconciliation never nests locks.
    drop(fs_guard);

    if !req.dry_run && !plan.pending_ups.is_empty() && !shutdown_ctrl.is_cancelled() {
        let uploaded_nodes =
            run_pooled_meta_uploads(&transfer_ctx, &write_pool, plan.pending_ups, &mut plan.out)
                .await;
        reconcile_uploaded_metadata(coord, &drive.drive_id, uploaded_nodes, &mut plan.out).await;
    }

    emit_sync_notifications(coord, &cfg, req, &rclone_hints, &plan.events, &out_root).await;
    Ok(plan.out)
}
