mod batch;
mod reconcile;

#[cfg(test)]
mod tests;

pub(super) use batch::execute_cloud_batch_rename;

use crate::engine::SyncCoordinator;
use crate::filemanager::{
    ensure_cloud_item_mutable_in_drive, notify_rclone_paths, resolve_drive_writable_pool_or_err,
};
use anyhow::{anyhow, Result};
use reconcile::push_rename_hints;
use std::collections::{HashMap, HashSet};

pub(super) async fn rename_cloud_item(
    coord: &SyncCoordinator,
    drive_id: &str,
    item_id: &str,
    new_name: String,
) -> Result<()> {
    let drive_id_q = drive_id.trim().to_string();
    let item_id_q = item_id.to_string();
    let (drive, acc, old_node, old_path) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = ensure_cloud_item_mutable_in_drive(&db, &item_id_q, &drive.drive_id)?;
            let old_path = db.resolve_node_path(&node.id).ok().flatten();
            Ok((drive, acc, node, old_path))
        })
        .await?;
    let write_pool =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "重命名云端文件").await?;

    coord
        .gdrive
        .pool()
        .rename_file_pooled(
            write_pool.call_ctx(),
            &write_pool.drive_id,
            &old_node.id,
            &new_name,
        )
        .await?;
    let should_fallback = match coord
        .reconcile_drive_after_cloud_mutation(&drive.drive_id, "FileManagerRename", 1)
        .await
    {
        Ok(outcome) => outcome.should_write_sqlite_fallback(),
        Err(e) => {
            coord.emit_log(
                "WARN",
                "FileManager",
                format!(
                    "云端项目 '{}' ({}) 已重命名为 '{}'，但重命名后同步追平失败: {}",
                    old_node.name, old_node.id, new_name, e
                ),
            );
            false
        }
    };
    if should_fallback {
        let item_id_w = old_node.id.clone();
        let new_name_w = new_name.clone();
        let new_path = {
            let drive_lock = coord.lock_for_drive(&drive.drive_id);
            let _guard = drive_lock.lock().await;
            coord
                .db
                .run_blocking_write(move |db| {
                    db.update_node_name(&item_id_w, &new_name_w)?;
                    db.resolve_node_path(&item_id_w)
                })
                .await?
        };
        let mut hints = Vec::new();
        push_rename_hints(&mut hints, old_path, new_path, old_node.is_dir);
        notify_rclone_paths(coord, hints).await;
    }
    Ok(())
}

pub(super) async fn collect_cloud_siblings(
    coord: &SyncCoordinator,
    drive_id: &str,
    parent_ids: HashSet<String>,
) -> Result<HashMap<String, HashSet<String>>> {
    let drive_id_q = drive_id.trim().to_string();
    coord
        .db
        .run_blocking(move |db| {
            let mut map: HashMap<String, HashSet<String>> = HashMap::new();
            for pid in parent_ids {
                let mut set = HashSet::new();
                if let Ok(children) = db.browse_children(&drive_id_q, &pid) {
                    for ch in children {
                        set.insert(ch.name);
                    }
                }
                map.insert(pid, set);
            }
            Ok(map)
        })
        .await
}
