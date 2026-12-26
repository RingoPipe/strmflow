use crate::engine::SyncCoordinator;
use crate::filemanager::security::ACCESS_DENIED_PREFIX;
use crate::filemanager::types::FmTransferReq;
use crate::filemanager::{
    ensure_cloud_node_belongs_to_drive, resolve_cloud_folder_in_drive,
    resolve_drive_writable_pool_or_err, validate_cloud_id, CloudWritePool,
};
use crate::models::{CloudNode, DriveRecord};
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;

pub(in super::super) struct CloudTransferContext {
    pub(in super::super) dst_drive: DriveRecord,
    pub(in super::super) dst_write_pool: CloudWritePool,
    pub(in super::super) src_trash_pool: Option<CloudWritePool>,
    pub(in super::super) dst_fid: String,
    pub(in super::super) same_drive: bool,
}

pub(super) async fn resolve_cloud_transfer_context(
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
    let dst_write_pool = resolve_drive_writable_pool_or_err(
        coord,
        &dst_drive,
        &dst_acc,
        dst_require_trash_move,
        action_desc,
    )
    .await?;

    let src_trash_pool = if !mutates_source {
        None
    } else if same_drive {
        Some(dst_write_pool.clone())
    } else {
        let (src_drive, src_acc) = src_pair.ok_or_else(|| anyhow!("源网盘不存在"))?;
        Some(
            resolve_drive_writable_pool_or_err(coord, &src_drive, &src_acc, true, "删除源云端文件")
                .await?,
        )
    };
    Ok(CloudTransferContext {
        dst_drive,
        dst_write_pool,
        src_trash_pool,
        dst_fid,
        same_drive,
    })
}

pub(super) async fn load_and_verify_transfer_nodes(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    item_ids: &[String],
    mutates_source: bool,
) -> Result<HashMap<String, (CloudNode, Option<String>)>> {
    let src_drive_id_check = src_drive_id.to_string();
    let item_ids_check = item_ids.to_vec();
    coord
        .db
        .run_blocking(move |db| {
            if !src_drive_id_check.is_empty() {
                // Upfront validate every source ID and batch-load all nodes in one SQLite read
                // so spoofed or cross-drive IDs fail before any Drive write runs.
                let mut validated_ids = Vec::with_capacity(item_ids_check.len());
                for raw_id in &item_ids_check {
                    let clean_id = validate_cloud_id(raw_id, "云端节点 ID")?;
                    if mutates_source
                        && (clean_id == src_drive_id_check || clean_id.eq_ignore_ascii_case("root"))
                    {
                        bail!(
                            "{}禁止重命名或删除网盘根目录 '{}'",
                            ACCESS_DENIED_PREFIX,
                            clean_id
                        );
                    }
                    validated_ids.push(clean_id);
                }
                if validated_ids.is_empty() {
                    return Ok(HashMap::new());
                }
                let id_refs: Vec<&str> = validated_ids.iter().map(String::as_str).collect();
                let nodes_map = db.get_nodes_with_paths_batch(&id_refs)?;
                for clean_id in &validated_ids {
                    let (node, _) = nodes_map.get(clean_id).ok_or_else(|| {
                        anyhow!(
                            "{}云端节点 '{}' 不存在或未同步到网盘 '{}'",
                            ACCESS_DENIED_PREFIX,
                            clean_id,
                            src_drive_id_check
                        )
                    })?;
                    ensure_cloud_node_belongs_to_drive(node, &src_drive_id_check)?;
                }
                return Ok(nodes_map);
            }

            let mut clean_ids = Vec::with_capacity(item_ids_check.len());
            for raw_id in &item_ids_check {
                clean_ids.push(validate_cloud_id(raw_id, "云端节点 ID")?);
            }
            if clean_ids.is_empty() {
                return Ok(HashMap::new());
            }
            let id_refs: Vec<&str> = clean_ids.iter().map(String::as_str).collect();
            db.get_nodes_with_paths_batch(&id_refs)
        })
        .await
}
