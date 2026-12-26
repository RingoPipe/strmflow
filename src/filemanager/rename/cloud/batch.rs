use super::reconcile::{
    reconcile_succeeded_cloud_renames, CloudBatchRenameReconcileGuard, CloudRenameItem,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::security::validate_single_name;
use crate::filemanager::types::{FmBatchRenamePreviewRow, FmOpResult};
use crate::filemanager::{
    ensure_cloud_item_mutable_in_drive, notify_rclone_paths, resolve_drive_writable_pool_or_err,
    CloudWritePool,
};
use anyhow::{anyhow, Result};
use std::sync::Arc;
use tokio::sync::Semaphore;

async fn prepare_cloud_batch_items(
    coord: &SyncCoordinator,
    active: &[&FmBatchRenamePreviewRow],
    out: &mut FmOpResult,
) -> Result<Vec<CloudRenameItem>> {
    let mut valid_rows = Vec::new();
    for row in active {
        let Ok(clean_new) = validate_single_name(&row.new_name) else {
            out.failed += 1;
            out.errors.push(format!("非法文件名 '{}'", row.new_name));
            continue;
        };
        valid_rows.push((row.id.trim().to_string(), row.old_name.clone(), clean_new));
    }
    coord
        .db
        .run_blocking(move |db| {
            let mut prepared = Vec::with_capacity(valid_rows.len());
            for (id, old_name, clean_new) in valid_rows {
                let old_node = db.get_node(&id).ok().flatten();
                let old_p = db.resolve_node_path(&id).ok().flatten();
                prepared.push((id, old_name, clean_new, old_node, old_p));
            }
            Ok(prepared)
        })
        .await
}

async fn spawn_cloud_rename_tasks(
    coord: &SyncCoordinator,
    write_pool: Arc<CloudWritePool>,
    prepared: Vec<CloudRenameItem>,
    streams: usize,
    guard: &mut CloudBatchRenameReconcileGuard,
) -> Result<()> {
    let sem = Arc::new(Semaphore::new(streams));
    let mut shutdown_rx = coord.shutdown_rx();
    for (id, old_name, clean_new, old_node, old_p) in prepared {
        if coord.is_shutting_down() {
            guard.join_set.abort_all();
            break;
        }
        let permit = tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                guard.join_set.abort_all();
                break;
            }
            permit = sem.clone().acquire_owned() => permit?,
        };
        if coord.is_shutting_down() {
            drop(permit);
            guard.join_set.abort_all();
            break;
        }
        let gdrive = coord.gdrive.clone();
        let pool = Arc::clone(&write_pool);
        guard.join_set.spawn(async move {
            let _permit = permit;
            match gdrive
                .pool()
                .rename_file_pooled(pool.call_ctx(), &pool.drive_id, &id, &clean_new)
                .await
            {
                Ok(_) => Ok((id, old_name, clean_new, old_node, old_p)),
                Err(e) => Err(format!("{} -> {}: {}", old_name, clean_new, e)),
            }
        });
    }
    Ok(())
}

async fn collect_cloud_rename_results(
    coord: &SyncCoordinator,
    guard: &mut CloudBatchRenameReconcileGuard,
    out: &mut FmOpResult,
) {
    let mut shutdown_rx = coord.shutdown_rx();
    loop {
        if coord.is_shutting_down() {
            while let Some(res) = guard.join_set.try_join_next() {
                if let Ok(Ok(item)) = res {
                    guard.succeeded_items.push(item);
                }
            }
            guard.join_set.abort_all();
            break;
        }
        tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                while let Some(res) = guard.join_set.try_join_next() {
                    if let Ok(Ok(item)) = res {
                        guard.succeeded_items.push(item);
                    }
                }
                guard.join_set.abort_all();
                break;
            }
            res = guard.join_set.join_next() => {
                let Some(res) = res else {
                    break;
                };
                match res {
                    Ok(Ok(item)) => guard.succeeded_items.push(item),
                    Ok(Err(e)) => {
                        out.failed += 1;
                        out.errors.push(e);
                    }
                    Err(e) if e.is_cancelled() => {}
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("重命名任务异常: {}", e));
                    }
                }
            }
        }
    }
}

pub(in crate::filemanager::rename) async fn execute_cloud_batch_rename(
    coord: &SyncCoordinator,
    drive_id: &str,
    active: &[&FmBatchRenamePreviewRow],
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let drive_id_q = drive_id.trim().to_string();
    let active_ids: Vec<String> = active.iter().map(|r| r.id.trim().to_string()).collect();
    let (drive, acc) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            for id in &active_ids {
                let _ = ensure_cloud_item_mutable_in_drive(&db, id, &drive.drive_id)?;
            }
            Ok((drive, acc))
        })
        .await?;
    let write_pool =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "批量重命名云端文件").await?;
    let streams = crate::gdrive::auto_cloud_write_streams(write_pool.accts.len(), 0)
        .min(active.len().max(1))
        .max(1);
    let prepared = prepare_cloud_batch_items(coord, active, &mut out).await?;
    let mut guard = CloudBatchRenameReconcileGuard::new(coord, drive.drive_id.clone());
    spawn_cloud_rename_tasks(coord, Arc::new(write_pool), prepared, streams, &mut guard).await?;
    collect_cloud_rename_results(coord, &mut guard, &mut out).await;
    if guard.succeeded_items.is_empty() {
        guard.disarm();
        return Ok(out);
    }
    for (_, old_name, clean_new, _, _) in &guard.succeeded_items {
        out.succeeded += 1;
        out.messages.push(format!("{} -> {}", old_name, clean_new));
    }
    let (hints, errs) =
        reconcile_succeeded_cloud_renames(coord, &drive.drive_id, &guard.succeeded_items).await;
    guard.disarm();
    out.errors.extend(errs);
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}
