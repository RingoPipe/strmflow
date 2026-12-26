use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::filemanager::types::FmOpResult;
use crate::filemanager::{
    ensure_cloud_item_mutable_in_drive, notify_rclone_paths, resolve_drive_writable_pool_or_err,
};
use crate::integrations::RcloneRefreshHint;
use anyhow::Result;
use futures::stream::{self, StreamExt};
use std::collections::HashSet;

use super::helpers::load_drive_and_account;

pub(in crate::filemanager::transfer) async fn delete_cloud_items(
    coord: &SyncCoordinator,
    drive_id: &str,
    item_ids: &[String],
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let drive_id_q = drive_id.trim().to_string();
    let item_ids_q = item_ids.to_vec();
    let (drive, acc, item_meta) = coord
        .db
        .run_blocking(move |db| {
            let (drive, acc) = load_drive_and_account(&db, &drive_id_q)?;
            let mut item_meta = Vec::with_capacity(item_ids_q.len());
            let mut seen_ids: HashSet<String> = HashSet::new();
            for id in item_ids_q {
                let node = ensure_cloud_item_mutable_in_drive(&db, &id, &drive.drive_id)?;
                if !seen_ids.insert(node.id.clone()) {
                    continue;
                }
                let old_p = db.resolve_node_path(&node.id).ok().flatten();
                item_meta.push((node, old_p));
            }
            Ok((drive, acc, item_meta))
        })
        .await?;
    let write_pool =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "删除云端文件").await?;
    let streams = crate::gdrive::auto_cloud_write_streams(write_pool.accts.len(), 0)
        .min(item_meta.len())
        .max(1);

    let mut trash_stream = stream::iter(item_meta)
        .map(|(node_owned, old_p)| {
            let write_pool = &write_pool;
            async move {
                match coord
                    .gdrive
                    .pool()
                    .trash_file_pooled(
                        &write_pool.accts,
                        &write_pool.pool_key,
                        write_pool.strategy,
                        write_pool.cooldown_secs,
                        &write_pool.drive_id,
                        &node_owned.id,
                    )
                    .await
                {
                    Ok(_) => Ok((node_owned, old_p)),
                    Err(e) => Err(format!("回收 '{}' 失败: {}", node_owned.id, e)),
                }
            }
        })
        .buffer_unordered(streams);

    let mut hints = Vec::new();
    let mut deleted_dir_ids = Vec::new();
    let mut deleted_file_ids = Vec::new();
    while let Some(res) = trash_stream.next().await {
        match res {
            Ok((node, old_p)) => {
                if let Some(op) = old_p {
                    out.messages.push(format!("已移入回收站 {}", op));
                    hints.push(RcloneRefreshHint {
                        path: op,
                        is_dir: node.is_dir,
                        is_deleted: true,
                    });
                } else {
                    out.messages.push(format!("已移入回收站 {}", node.id));
                }
                if node.is_dir {
                    deleted_dir_ids.push(node.id);
                } else {
                    deleted_file_ids.push(node.id);
                }
                out.succeeded += 1;
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(e);
            }
        }
    }

    reconcile_after_cloud_delete(
        coord,
        &drive.drive_id,
        &deleted_dir_ids,
        &deleted_file_ids,
        hints,
        &mut out,
    )
    .await;
    Ok(out)
}

async fn reconcile_after_cloud_delete(
    coord: &SyncCoordinator,
    drive_id: &str,
    deleted_dir_ids: &[String],
    deleted_file_ids: &[String],
    hints: Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    let deleted_count = deleted_dir_ids.len() + deleted_file_ids.len();
    if deleted_count == 0 {
        return;
    }

    match coord
        .reconcile_drive_after_cloud_mutation(drive_id, "FileManagerDelete", deleted_count)
        .await
    {
        Ok(
            ReconcileOutcome::Committed
            | ReconcileOutcome::Deferred
            | ReconcileOutcome::FallbackRequired,
        ) => {}
        Ok(ReconcileOutcome::Untokenized) => {
            let db_res = {
                let drive_lock = coord.lock_for_drive(drive_id);
                let _guard = drive_lock.lock().await;
                coord
                    .db
                    .commit_incremental_batch(
                        drive_id,
                        &[],
                        deleted_dir_ids,
                        deleted_file_ids,
                        None,
                    )
                    .await
            };
            if let Err(e) = db_res {
                out.errors.push(format!("更新本地目录树失败: {}", e));
            }
            notify_rclone_paths(coord, hints).await;
        }
        Err(e) => {
            out.errors.push(format!("删除后同步追平失败: {}", e));
        }
    }
}
