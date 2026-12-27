use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{run_blocking_fs, BlockingFsTier};
use crate::filemanager::security::{
    path_to_display_slash, resolve_allowed_existing_path_with_roots,
    resolve_allowed_target_path_with_roots,
};
use crate::filemanager::types::FmSyncSelectedReq;
use crate::filemanager::{ensure_cloud_node_belongs_to_drive, validate_cloud_id};
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, DriveRecord, GoogleAccount, MetaDownloadSource, SyncTask};
use anyhow::{anyhow, Result};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) type SyncCandidatesResult = (Vec<(CloudNode, String)>, Vec<RcloneRefreshHint>);

pub(super) async fn load_sync_context(
    coord: &SyncCoordinator,
    req: &FmSyncSelectedReq,
) -> Result<(DriveRecord, GoogleAccount, Option<SyncTask>, String)> {
    let drive_id_q = req.drive_id.trim().to_string();
    let task_id_q = req.task_id.trim().to_string();
    let first_item_id = req.item_ids.first().cloned();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let maybe_task = if !task_id_q.is_empty() {
                Some(
                    db.get_task(&task_id_q)?
                        .ok_or_else(|| anyhow!("同步任务不存在"))?,
                )
            } else {
                None
            };
            let first_node_path = first_item_id
                .as_deref()
                .and_then(|id| validate_cloud_id(id, "云端节点 ID").ok())
                .and_then(|id| db.get_node(&id).ok().flatten())
                .filter(|node| node.drive_id == drive.drive_id)
                .and_then(|node| db.resolve_node_path(&node.id).ok().flatten())
                .unwrap_or_default();
            Ok((drive, acc, maybe_task, first_node_path))
        })
        .await
}

pub(super) async fn validate_sync_local_dirs(
    coord: &SyncCoordinator,
    allowed_roots: Arc<Vec<PathBuf>>,
    out_root_raw: PathBuf,
    base_task: &mut SyncTask,
) -> Result<PathBuf> {
    let coord_init = coord.clone();
    let mount_root_raw = base_task.local_mount_root.clone();
    let need_local_mount = base_task.meta_download_source == MetaDownloadSource::LocalMount
        && !mount_root_raw.trim().is_empty();
    let (out_root, validated_mount) = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "同步输出目录校验",
        move || -> Result<_> {
            let out_root = resolve_allowed_target_path_with_roots(
                &coord_init,
                &out_root_raw.to_string_lossy(),
                &allowed_roots,
            )?;
            let validated_mount = if need_local_mount {
                let valid_mount = resolve_allowed_existing_path_with_roots(
                    &coord_init,
                    mount_root_raw.trim(),
                    &allowed_roots,
                )?;
                Some(path_to_display_slash(&valid_mount))
            } else {
                None
            };
            Ok((out_root, validated_mount))
        },
    )
    .await?;

    if let Some(valid_mount) = validated_mount {
        base_task.local_mount_root = valid_mount;
    }
    Ok(out_root)
}

fn collect_candidates_in_db(
    db: &crate::db::BlockingReadDb,
    item_ids: &[String],
    drive_id: &str,
    drive_name: &str,
    notify_rclone: bool,
) -> Result<SyncCandidatesResult> {
    let mut candidates: Vec<(CloudNode, String)> = Vec::new();
    let mut rclone_hints = Vec::new();
    let mut seen_ids = HashSet::new();
    for id in item_ids {
        let clean_id = validate_cloud_id(id, "云端节点 ID")?;
        let Some(node) = db.get_node(&clean_id)? else {
            continue;
        };
        ensure_cloud_node_belongs_to_drive(&node, drive_id)?;
        if node.is_dir {
            let folder_full = db
                .resolve_node_path(&node.id)?
                .unwrap_or_else(|| format!("/{}/{}", drive_name, node.name));
            if notify_rclone {
                rclone_hints.push(RcloneRefreshHint {
                    path: folder_full.clone(),
                    is_dir: true,
                    is_deleted: false,
                });
            }
            let sub = db.list_subtree_files_with_rel_path(drive_id, &node.id)?;
            for (child, rel) in sub {
                if !child.is_dir && seen_ids.insert(child.id.clone()) {
                    let full = format!("{}/{}", folder_full.trim_end_matches('/'), rel);
                    candidates.push((child, full));
                }
            }
        } else if seen_ids.insert(node.id.clone()) {
            let full = db.resolve_node_path(&node.id)?.unwrap_or_else(|| {
                format!(
                    "/{}/{}",
                    Database::sanitize_drive_segment(drive_name),
                    Database::sanitize_drive_segment(&node.name)
                )
            });
            if notify_rclone {
                rclone_hints.push(RcloneRefreshHint {
                    path: full.clone(),
                    is_dir: false,
                    is_deleted: false,
                });
            }
            candidates.push((node, full));
        }
    }
    Ok((candidates, rclone_hints))
}

pub(super) async fn collect_sync_candidates(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    req: &FmSyncSelectedReq,
) -> Result<SyncCandidatesResult> {
    let item_ids_q = req.item_ids.clone();
    let drive_id_q = drive.drive_id.clone();
    let drive_name_q = drive.drive_name.clone();
    let notify_rclone_q = req.notify_rclone;
    coord
        .db
        .run_blocking(move |db| {
            collect_candidates_in_db(
                &db,
                &item_ids_q,
                &drive_id_q,
                &drive_name_q,
                notify_rclone_q,
            )
        })
        .await
}
