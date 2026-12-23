use crate::engine::SyncCoordinator;
use crate::filemanager::types::FmEntry;
use crate::filemanager::{
    notify_rclone_paths, resolve_cloud_folder_in_drive, resolve_drive_writable_pool_or_err,
};
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, DriveRecord};
use anyhow::Result;

use super::helpers::load_drive_and_account;

pub(in crate::filemanager::transfer) async fn mkdir_cloud(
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
            let (drive, acc) = load_drive_and_account(&db, &drive_id_q)?;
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
    let full_p_opt = resolve_or_fallback_mkdir_path(coord, &drive, &node, should_fallback).await?;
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

async fn resolve_or_fallback_mkdir_path(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    node: &CloudNode,
    should_fallback: bool,
) -> Result<Option<String>> {
    if !should_fallback {
        let node_id_q = node.id.clone();
        return coord
            .db
            .run_blocking(move |db| db.resolve_node_path(&node_id_q))
            .await;
    }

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
    Ok(full_p)
}
