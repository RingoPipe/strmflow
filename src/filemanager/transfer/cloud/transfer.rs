use super::context::{
    load_and_verify_transfer_nodes, resolve_cloud_transfer_context, CloudTransferContext,
};
use crate::db::CloudTransferDbBatch;
use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::filemanager::notify_rclone_paths;
use crate::filemanager::transfer::cloud_copy::copy_cloud_items_batch;
use crate::filemanager::types::{FmOpResult, FmTransferReq};
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;
use anyhow::Result;
use futures::stream::{self, StreamExt};
use std::collections::{HashMap, HashSet};

pub(super) async fn move_cloud_items_same_drive_batch(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    item_ids: &[String],
    nodes_map: &HashMap<String, (CloudNode, Option<String>)>,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    let mut move_jobs: Vec<(CloudNode, Option<String>)> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    for id in item_ids {
        let clean_id = id.trim();
        let Some((node, old_p)) = nodes_map.get(clean_id) else {
            out.failed += 1;
            out.errors.push(format!("未找到云端节点 {}", clean_id));
            continue;
        };
        if node.parent_id == ctx.dst_fid
            || node.id == ctx.dst_fid
            || !seen_ids.insert(node.id.clone())
        {
            continue;
        }
        move_jobs.push((node.clone(), old_p.clone()));
    }
    if move_jobs.is_empty() {
        return;
    }

    let max_streams =
        crate::gdrive::auto_cloud_write_streams(ctx.dst_write_pool.accts.len(), 0).max(1);
    let concurrency = max_streams.min(move_jobs.len()).max(1);
    let pool_ctx = ctx.dst_write_pool.call_ctx();

    let mut move_stream = stream::iter(move_jobs)
        .map(|(node, old_p)| async move {
            match coord
                .gdrive
                .pool()
                .move_file_parent_pooled(
                    pool_ctx,
                    &ctx.dst_drive.drive_id,
                    &node.id,
                    &node.parent_id,
                    &ctx.dst_fid,
                )
                .await
            {
                Ok(_) => Ok((node, old_p)),
                Err(e) => Err(format!("移动 '{}' 失败: {}", node.name, e)),
            }
        })
        .buffer_unordered(concurrency);

    let mut succeeded_moves: Vec<(CloudNode, Option<String>)> = Vec::new();
    while let Some(res) = move_stream.next().await {
        match res {
            Ok(item) => succeeded_moves.push(item),
            Err(e) => {
                out.failed += 1;
                out.errors.push(e);
            }
        }
    }
    if succeeded_moves.is_empty() {
        return;
    }

    for (node, _) in &succeeded_moves {
        out.succeeded += 1;
        out.messages.push(format!("已移动 {}", node.name));
    }

    match coord
        .reconcile_drive_after_cloud_mutation(
            &ctx.dst_drive.drive_id,
            "FileManagerMove",
            succeeded_moves.len(),
        )
        .await
    {
        Ok(
            ReconcileOutcome::Committed
            | ReconcileOutcome::Deferred
            | ReconcileOutcome::FallbackRequired,
        ) => {}
        Ok(ReconcileOutcome::Untokenized) => {
            let mut db_batch = CloudTransferDbBatch {
                parent_updates: Vec::with_capacity(succeeded_moves.len()),
                refresh_drive_ids: vec![ctx.dst_drive.drive_id.clone()],
                resolve_path_ids: Vec::with_capacity(succeeded_moves.len()),
                ..Default::default()
            };
            for (node, _) in &succeeded_moves {
                db_batch
                    .parent_updates
                    .push((node.id.clone(), ctx.dst_fid.clone()));
                db_batch.resolve_path_ids.push(node.id.clone());
            }
            let db_res = {
                let drive_lock = coord.lock_for_drive(&ctx.dst_drive.drive_id);
                let _guard = drive_lock.lock().await;
                coord.db.commit_cloud_transfer_batch(db_batch).await
            };
            match db_res {
                Ok(mut new_paths) => {
                    for (node, old_p) in succeeded_moves {
                        let new_p = new_paths.remove(&node.id).flatten();
                        if let Some(op) = old_p {
                            hints.push(RcloneRefreshHint {
                                path: op,
                                is_dir: node.is_dir,
                                is_deleted: true,
                            });
                        }
                        if let Some(np) = new_p {
                            hints.push(RcloneRefreshHint {
                                path: np,
                                is_dir: node.is_dir,
                                is_deleted: false,
                            });
                        }
                    }
                }
                Err(e) => {
                    out.errors.push(format!("更新本地目录树失败: {}", e));
                }
            }
        }
        Err(e) => {
            out.errors.push(format!("移动后同步追平失败: {}", e));
        }
    }
}

pub(in super::super) async fn transfer_cloud_to_cloud(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let ctx = resolve_cloud_transfer_context(coord, req, is_move).await?;
    let nodes_map = load_and_verify_transfer_nodes(
        coord,
        req.src_drive_id.trim(),
        &req.item_ids,
        is_move || req.delete_source,
    )
    .await?;

    let mut hints = Vec::new();
    if is_move && ctx.same_drive {
        move_cloud_items_same_drive_batch(
            coord,
            &ctx,
            &req.item_ids,
            &nodes_map,
            &mut hints,
            &mut out,
        )
        .await;
    } else {
        copy_cloud_items_batch(coord, &ctx, &req.item_ids, &nodes_map, &mut hints, &mut out).await;
    }
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}
