use crate::engine::SyncCoordinator;
use crate::filemanager::{ensure_cloud_node_belongs_to_drive, validate_cloud_id};
use crate::models::{CloudNode, DriveRecord, GoogleAccount};
use anyhow::{anyhow, Result};

pub(super) type FetchedCloudItem = (CloudNode, Vec<(CloudNode, String)>);

pub(super) async fn load_cloud_download_items(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    item_ids: &[String],
) -> Result<(DriveRecord, GoogleAccount, Vec<FetchedCloudItem>, usize)> {
    let src_drive_id_q = src_drive_id.trim().to_string();
    let item_ids_q = item_ids.to_vec();
    coord
        .db
        .run_blocking(move |db| {
            let src_drive = db
                .get_drive(&src_drive_id_q)?
                .ok_or_else(|| anyhow!("源网盘不存在"))?;
            let src_acc = db
                .get_account(&src_drive.account_id)?
                .ok_or_else(|| anyhow!("未找到源网盘账号"))?;
            let mut fetched = Vec::with_capacity(item_ids_q.len());
            let mut missing = 0usize;
            for id in &item_ids_q {
                let clean_id = validate_cloud_id(id, "云端节点 ID")?;
                let Some(node) = db.get_node(&clean_id)? else {
                    missing += 1;
                    continue;
                };
                ensure_cloud_node_belongs_to_drive(&node, &src_drive.drive_id)?;
                let sub = if node.is_dir {
                    db.list_subtree_files_with_rel_path(&src_drive.drive_id, &node.id)?
                } else {
                    Vec::new()
                };
                fetched.push((node, sub));
            }
            Ok((src_drive, src_acc, fetched, missing))
        })
        .await
}
