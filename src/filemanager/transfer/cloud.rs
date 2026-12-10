use super::super::security::ACCESS_DENIED_PREFIX;
use super::super::types::{FmEntry, FmOpResult, FmTransferReq};
use super::super::{
    ensure_cloud_item_mutable_in_drive, ensure_cloud_node_belongs_to_drive, notify_rclone_paths,
    resolve_cloud_folder_in_drive, resolve_drive_writable_pool_or_err, validate_cloud_id,
};
use super::cloud_copy::copy_cloud_item;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, DriveRecord, GoogleAccount};
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;
use tokio::sync::Semaphore;

pub(super) struct CloudTransferContext {
    pub(super) dst_drive: DriveRecord,
    pub(super) dst_acc: GoogleAccount,
    pub(super) dst_write_acc: GoogleAccount,
    pub(super) src_trash_acc: Option<GoogleAccount>,
    pub(super) dst_fid: String,
    pub(super) same_drive: bool,
}

pub(super) async fn mkdir_cloud(
    coord: &SyncCoordinator,
    drive_id: &str,
    parent_id: &str,
    name: String,
) -> Result<FmEntry> {
    let drive_id_q = drive_id.trim().to_string();
    let parent_id_q = parent_id.to_string();
    let (drive, acc, pid) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let pid = resolve_cloud_folder_in_drive(&db, &parent_id_q, &drive.drive_id)?;
            Ok((drive, acc, pid))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, false, "创建云端文件夹").await?;
    let write_acc = &write_accts[0];
    let node = coord
        .gdrive
        .create_folder(write_acc, &drive.drive_id, &pid, &name)
        .await?;
    let node_for_db = node.clone();
    let drive_id_w = drive.drive_id.clone();
    let full_p_opt = coord
        .db
        .run_blocking_write(move |db| {
            db.upsert_node(&node_for_db)?;
            let _ = db.refresh_drive_node_count(&drive_id_w);
            Ok(db.resolve_node_path(&node_for_db.id).ok().flatten())
        })
        .await?;
    let path = if let Some(full_p) = full_p_opt {
        notify_rclone_paths(
            coord,
            vec![RcloneRefreshHint {
                path: full_p.clone(),
                is_dir: true,
                is_deleted: false,
            }],
        )
        .await;
        full_p
    } else {
        format!("/{}/{}", drive.drive_name, name)
    };
    Ok(FmEntry {
        id: node.id,
        name: node.name,
        path,
        parent_id: pid,
        is_dir: true,
        size: 0,
        modified_time: node.modified_time,
        ext: String::new(),
        media_kind: "dir".into(),
        strm_target: None,
    })
}

pub(super) async fn delete_cloud_items(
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
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let mut item_meta = Vec::with_capacity(item_ids_q.len());
            for id in item_ids_q {
                let node = ensure_cloud_item_mutable_in_drive(&db, &id, &drive.drive_id)?;
                let old_p = db.resolve_node_path(&node.id).ok().flatten();
                item_meta.push((node.id, node.is_dir, old_p));
            }
            Ok((drive, acc, item_meta))
        })
        .await?;
    let (write_pool, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "删除云端文件").await?;
    let streams =
        crate::gdrive::auto_cloud_write_streams(write_pool.len(), 0).min(item_meta.len().max(1));
    let sem = Arc::new(Semaphore::new(streams));
    let write_pool = Arc::new(write_pool);

    let mut handles = Vec::with_capacity(item_meta.len());
    for (idx, (id_owned, is_dir, old_p)) in item_meta.into_iter().enumerate() {
        let permit = sem.clone().acquire_owned().await?;
        let gdrive = coord.gdrive.clone();
        let db = coord.db.clone();
        let w_acc = write_pool[idx % write_pool.len()].clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            match gdrive.trash_file(&w_acc, &id_owned).await {
                Ok(_) => {
                    if is_dir {
                        let _ = db.delete_node_subtree(&id_owned).await;
                    } else {
                        let _ = db.delete_single_node(&id_owned).await;
                    }
                    Ok((id_owned, is_dir, old_p))
                }
                Err(e) => Err(format!("回收 '{}' 失败: {}", id_owned, e)),
            }
        }));
    }

    let mut hints = Vec::new();
    for h in handles {
        match h.await {
            Ok(Ok((id, is_dir, old_p))) => {
                if let Some(op) = old_p {
                    hints.push(RcloneRefreshHint {
                        path: op.clone(),
                        is_dir,
                        is_deleted: true,
                    });
                    out.messages.push(format!("已移入回收站 {}", op));
                } else {
                    out.messages.push(format!("已移入回收站 {}", id));
                }
                out.succeeded += 1;
            }
            Ok(Err(e)) => {
                out.failed += 1;
                out.errors.push(e);
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!("回收任务异常: {}", e));
            }
        }
    }
    let _ = coord.db.refresh_drive_node_count(&drive.drive_id).await;
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}

async fn resolve_cloud_transfer_context(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
) -> Result<CloudTransferContext> {
    let src_drive_id = req.src_drive_id.trim();
    let dst_drive_id = req.dst_drive_id.trim();
    let mutates_source = is_move || req.delete_source;
    if mutates_source && src_drive_id.is_empty() {
        bail!(
            "{}移动或删除源云端文件时必须指定源网盘",
            ACCESS_DENIED_PREFIX
        );
    }
    let dst_drive_id_q = dst_drive_id.to_string();
    let src_drive_id_q = src_drive_id.to_string();
    let dst_folder_id_q = req.dst_folder_id.clone();
    let (dst_drive, dst_acc, dst_fid, src_pair) = coord
        .db
        .run_blocking(move |db| {
            let dst_drive = db
                .get_drive(&dst_drive_id_q)?
                .ok_or_else(|| anyhow!("目标网盘不存在"))?;
            let dst_acc = db
                .get_account(&dst_drive.account_id)?
                .ok_or_else(|| anyhow!("未找到目标网盘账号"))?;
            let dst_fid =
                resolve_cloud_folder_in_drive(&db, &dst_folder_id_q, &dst_drive.drive_id)?;
            let same_drive = !src_drive_id_q.is_empty() && src_drive_id_q == dst_drive.drive_id;
            let src_pair = if mutates_source && !same_drive {
                let src_drive = db
                    .get_drive(&src_drive_id_q)?
                    .ok_or_else(|| anyhow!("源网盘不存在"))?;
                let src_acc = db
                    .get_account(&src_drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到源网盘账号"))?;
                Some((src_drive, src_acc))
            } else {
                None
            };
            Ok((dst_drive, dst_acc, dst_fid, src_pair))
        })
        .await?;

    let same_drive = !src_drive_id.is_empty() && src_drive_id == dst_drive.drive_id;
    let dst_require_trash_move = mutates_source && same_drive;
    let action_desc = if is_move {
        "移动云端文件"
    } else {
        "复制云端文件"
    };
    let (dst_write_accts, _, _, _) = resolve_drive_writable_pool_or_err(
        coord,
        &dst_drive,
        &dst_acc,
        dst_require_trash_move,
        action_desc,
    )
    .await?;
    let dst_write_acc = dst_write_accts[0].clone();

    let src_trash_acc = if !mutates_source {
        None
    } else if same_drive {
        Some(dst_write_acc.clone())
    } else {
        let (src_drive, src_acc) = src_pair.ok_or_else(|| anyhow!("源网盘不存在"))?;
        let (src_write_accts, _, _, _) =
            resolve_drive_writable_pool_or_err(coord, &src_drive, &src_acc, true, "删除源云端文件")
                .await?;
        Some(src_write_accts[0].clone())
    };
    Ok(CloudTransferContext {
        dst_drive,
        dst_acc,
        dst_write_acc,
        src_trash_acc,
        dst_fid,
        same_drive,
    })
}

fn verify_source_node_in_db(
    db: &crate::db::BlockingReadDb,
    id: &str,
    src_drive_id: &str,
    mutates_source: bool,
) -> Result<()> {
    if mutates_source {
        let _ = ensure_cloud_item_mutable_in_drive(db, id, src_drive_id)?;
        return Ok(());
    }
    let clean_id = validate_cloud_id(id, "云端节点 ID")?;
    let node = db.get_node(&clean_id)?.ok_or_else(|| {
        anyhow!(
            "{}云端节点 '{}' 不存在或未同步到网盘 '{}'",
            ACCESS_DENIED_PREFIX,
            clean_id,
            src_drive_id
        )
    })?;
    ensure_cloud_node_belongs_to_drive(&node, src_drive_id)
}

async fn verify_source_drive_ownership(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    item_ids: &[String],
    mutates_source: bool,
) -> Result<()> {
    if src_drive_id.is_empty() {
        return Ok(());
    }
    // Upfront verify every source node is valid, present in gd_nodes, and belongs to the
    // authorized source drive so spoofed or injected item IDs cannot bypass read_only_lock.
    let item_ids_check = item_ids.to_vec();
    let src_drive_id_check = src_drive_id.to_string();
    coord
        .db
        .run_blocking(move |db| {
            for id in &item_ids_check {
                verify_source_node_in_db(&db, id, &src_drive_id_check, mutates_source)?;
            }
            Ok(())
        })
        .await
}

async fn move_cloud_item_same_drive(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    node: &CloudNode,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    if node.parent_id == ctx.dst_fid || node.id == ctx.dst_fid {
        return;
    }
    let old_p = coord.db.resolve_node_path(&node.id).await.ok().flatten();
    match coord
        .gdrive
        .move_file_parent(&ctx.dst_write_acc, &node.id, &node.parent_id, &ctx.dst_fid)
        .await
    {
        Ok(_) => {
            let nid_w = node.id.clone();
            let dfid_w = ctx.dst_fid.clone();
            let new_p = coord
                .db
                .run_blocking_write(move |db| {
                    let _ = db.update_node_parent(&nid_w, &dfid_w);
                    Ok(db.resolve_node_path(&nid_w).ok().flatten())
                })
                .await
                .ok()
                .flatten();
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
            out.succeeded += 1;
            out.messages.push(format!("已移动 {}", node.name));
        }
        Err(e) => {
            out.failed += 1;
            out.errors.push(format!("移动 '{}' 失败: {}", node.name, e));
        }
    }
}

pub(super) async fn transfer_cloud_to_cloud(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let ctx = resolve_cloud_transfer_context(coord, req, is_move).await?;
    verify_source_drive_ownership(
        coord,
        req.src_drive_id.trim(),
        &req.item_ids,
        is_move || req.delete_source,
    )
    .await?;

    let mut hints = Vec::new();
    for id in &req.item_ids {
        let clean_id = id.trim();
        let Some(node) = coord.db.get_node(clean_id).await? else {
            out.failed += 1;
            out.errors.push(format!("未找到云端节点 {}", clean_id));
            continue;
        };
        if is_move && ctx.same_drive {
            move_cloud_item_same_drive(coord, &ctx, &node, &mut hints, &mut out).await;
        } else {
            copy_cloud_item(coord, &ctx, &node, &mut hints, &mut out).await;
        }
    }
    let _ = coord
        .db
        .refresh_drive_node_count(&ctx.dst_drive.drive_id)
        .await;
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}
