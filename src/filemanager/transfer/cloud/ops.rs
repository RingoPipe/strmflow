use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::filemanager::types::{FmEntry, FmOpResult};
use crate::filemanager::{
    ensure_cloud_item_mutable_in_drive, notify_rclone_paths, resolve_cloud_folder_in_drive,
    resolve_drive_writable_pool_or_err,
};
use crate::integrations::RcloneRefreshHint;
use anyhow::{anyhow, Result};
use futures::stream::{self, StreamExt};

pub(in super::super) async fn mkdir_cloud(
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
    let write_pool =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, false, "创建云端文件夹").await?;
    let node = coord
        .gdrive
        .pool()
        .create_folder_pooled(
            crate::gdrive::PoolCallCtx {
                candidates: &write_pool.accts,
                pool_key: &write_pool.pool_key,
                strategy: write_pool.strategy,
                cooldown_base_secs: write_pool.cooldown_secs,
            },
            &write_pool.drive_id,
            &pid,
            &name,
        )
        .await?;
    let should_fallback = match coord
        .reconcile_drive_after_cloud_mutation(&drive.drive_id, "FileManagerMkdir", 1)
        .await
    {
        Ok(outcome) => outcome.should_write_sqlite_fallback(),
        Err(e) => {
            coord.emit_log(
                "WARN",
                "FileManager",
                format!(
                    "云端文件夹 '{}' ({}) 已创建，但创建后同步追平失败: {}",
                    node.name, node.id, e
                ),
            );
            false
        }
    };
    let full_p_opt = if !should_fallback {
        let node_id_q = node.id.clone();
        coord
            .db
            .run_blocking(move |db| db.resolve_node_path(&node_id_q))
            .await?
    } else {
        let node_for_db = node.clone();
        let drive_id_w = drive.drive_id.clone();
        let drive_lock = coord.lock_for_drive(&drive.drive_id);
        let full_p = {
            let _guard = drive_lock.lock().await;
            coord
                .db
                .run_blocking_write(move |db| {
                    db.upsert_node(&node_for_db)?;
                    db.refresh_drive_node_count(&drive_id_w)?;
                    db.resolve_node_path(&node_for_db.id)
                })
                .await?
        };
        if let Some(ref p) = full_p {
            notify_rclone_paths(
                coord,
                vec![RcloneRefreshHint {
                    path: p.clone(),
                    is_dir: true,
                    is_deleted: false,
                }],
            )
            .await;
        }
        full_p
    };
    let path = full_p_opt.unwrap_or_else(|| format!("/{}/{}", drive.drive_name, name));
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

pub(in super::super) async fn delete_cloud_items(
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
                let id_owned = node_owned.id.clone();
                match coord
                    .gdrive
                    .pool()
                    .trash_file_pooled(
                        &write_pool.accts,
                        &write_pool.pool_key,
                        write_pool.strategy,
                        write_pool.cooldown_secs,
                        &write_pool.drive_id,
                        &id_owned,
                    )
                    .await
                {
                    Ok(_) => Ok((node_owned, old_p)),
                    Err(e) => Err(format!("回收 '{}' 失败: {}", id_owned, e)),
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
                if node.is_dir {
                    deleted_dir_ids.push(node.id.clone());
                } else {
                    deleted_file_ids.push(node.id.clone());
                }
                if let Some(ref op) = old_p {
                    hints.push(RcloneRefreshHint {
                        path: op.clone(),
                        is_dir: node.is_dir,
                        is_deleted: true,
                    });
                    out.messages.push(format!("已移入回收站 {}", op));
                } else {
                    out.messages.push(format!("已移入回收站 {}", node.id));
                }
                out.succeeded += 1;
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(e);
            }
        }
    }
    let deleted_count = deleted_dir_ids.len() + deleted_file_ids.len();
    if deleted_count > 0 {
        match coord
            .reconcile_drive_after_cloud_mutation(
                &drive.drive_id,
                "FileManagerDelete",
                deleted_count,
            )
            .await
        {
            Ok(
                ReconcileOutcome::Committed
                | ReconcileOutcome::Deferred
                | ReconcileOutcome::FallbackRequired,
            ) => {}
            Ok(ReconcileOutcome::Untokenized) => {
                let db_res = {
                    let drive_lock = coord.lock_for_drive(&drive.drive_id);
                    let _guard = drive_lock.lock().await;
                    coord
                        .db
                        .commit_incremental_batch(
                            &drive.drive_id,
                            &[],
                            &deleted_dir_ids,
                            &deleted_file_ids,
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
    Ok(out)
}
