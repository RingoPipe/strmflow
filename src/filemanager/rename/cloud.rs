use super::super::security::validate_single_name;
use super::super::types::{FmBatchRenamePreviewRow, FmOpResult};
use super::super::{
    ensure_cloud_node_belongs_to_drive, notify_rclone_paths, resolve_drive_writable_pool_or_err,
};
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::GoogleAccount;
use anyhow::{anyhow, Result};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

type CloudRenameItem = (usize, String, String, String, bool, Option<String>);
type CloudRenameOutcome =
    std::result::Result<(String, String, bool, Option<String>, Option<String>), String>;

pub(super) async fn rename_cloud_item(
    coord: &SyncCoordinator,
    drive_id: &str,
    item_id: &str,
    new_name: String,
) -> Result<()> {
    let drive_id_q = drive_id.trim().to_string();
    let item_id_q = item_id.trim().to_string();
    let (drive, acc, is_dir, old_path) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db.get_node(&item_id_q)?;
            if let Some(ref n) = node {
                ensure_cloud_node_belongs_to_drive(n, &drive.drive_id)?;
            }
            let is_dir = node.as_ref().map(|n| n.is_dir).unwrap_or(false);
            let old_path = db.resolve_node_path(&item_id_q).ok().flatten();
            Ok((drive, acc, is_dir, old_path))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "重命名云端文件").await?;
    let write_acc = &write_accts[0];

    coord
        .gdrive
        .rename_file(write_acc, item_id.trim(), &new_name)
        .await?;
    let item_id_w = item_id.trim().to_string();
    let new_name_w = new_name.clone();
    let new_path = coord
        .db
        .run_blocking_write(move |db| {
            db.update_node_name(&item_id_w, &new_name_w)?;
            Ok(db.resolve_node_path(&item_id_w).ok().flatten())
        })
        .await?;

    let mut hints = Vec::new();
    push_rename_hints(&mut hints, old_path, new_path, is_dir);
    notify_rclone_paths(coord, hints).await;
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

fn push_rename_hints(
    hints: &mut Vec<RcloneRefreshHint>,
    old_path: Option<String>,
    new_path: Option<String>,
    is_dir: bool,
) {
    if let Some(op) = old_path {
        hints.push(RcloneRefreshHint {
            path: op,
            is_dir,
            is_deleted: true,
        });
    }
    if let Some(np) = new_path {
        hints.push(RcloneRefreshHint {
            path: np,
            is_dir,
            is_deleted: false,
        });
    }
}

async fn prepare_cloud_batch_items(
    coord: &SyncCoordinator,
    active: &[&FmBatchRenamePreviewRow],
    out: &mut FmOpResult,
) -> Result<Vec<CloudRenameItem>> {
    let mut valid_rows = Vec::new();
    for (idx, row) in active.iter().enumerate() {
        let Ok(clean_new) = validate_single_name(&row.new_name) else {
            out.failed += 1;
            out.errors.push(format!("非法文件名 '{}'", row.new_name));
            continue;
        };
        valid_rows.push((idx, row.id.clone(), row.old_name.clone(), clean_new));
    }
    coord
        .db
        .run_blocking(move |db| {
            let mut prepared = Vec::with_capacity(valid_rows.len());
            for (idx, id, old_name, clean_new) in valid_rows {
                let is_dir = db
                    .get_node(&id)
                    .ok()
                    .flatten()
                    .map(|n| n.is_dir)
                    .unwrap_or(false);
                let old_p = db.resolve_node_path(&id).ok().flatten();
                prepared.push((idx, id, old_name, clean_new, is_dir, old_p));
            }
            Ok(prepared)
        })
        .await
}

async fn spawn_cloud_rename_tasks(
    coord: &SyncCoordinator,
    write_pool: Arc<Vec<GoogleAccount>>,
    prepared: Vec<CloudRenameItem>,
    streams: usize,
) -> Result<Vec<JoinHandle<CloudRenameOutcome>>> {
    let sem = Arc::new(Semaphore::new(streams));
    let mut handles = Vec::with_capacity(prepared.len());
    for (idx, id, old_name, clean_new, is_dir, old_p) in prepared {
        let permit = sem.clone().acquire_owned().await?;
        let gdrive = coord.gdrive.clone();
        let db = coord.db.clone();
        let w_acc = write_pool[idx % write_pool.len()].clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            match gdrive.rename_file(&w_acc, &id, &clean_new).await {
                Ok(_) => {
                    let id_w = id.clone();
                    let name_w = clean_new.clone();
                    let new_p = db
                        .run_blocking_write(move |db| {
                            let _ = db.update_node_name(&id_w, &name_w);
                            Ok(db.resolve_node_path(&id_w).ok().flatten())
                        })
                        .await
                        .ok()
                        .flatten();
                    Ok((old_name, clean_new, is_dir, old_p, new_p))
                }
                Err(e) => Err(format!("{} -> {}: {}", old_name, clean_new, e)),
            }
        }));
    }
    Ok(handles)
}

async fn collect_cloud_rename_results(
    handles: Vec<JoinHandle<CloudRenameOutcome>>,
    out: &mut FmOpResult,
) -> Vec<RcloneRefreshHint> {
    let mut hints = Vec::new();
    for h in handles {
        match h.await {
            Ok(Ok((old_name, clean_new, is_dir, old_p, new_p))) => {
                push_rename_hints(&mut hints, old_p, new_p, is_dir);
                out.succeeded += 1;
                out.messages.push(format!("{} -> {}", old_name, clean_new));
            }
            Ok(Err(e)) => {
                out.failed += 1;
                out.errors.push(e);
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!("重命名任务异常: {}", e));
            }
        }
    }
    hints
}

pub(super) async fn execute_cloud_batch_rename(
    coord: &SyncCoordinator,
    drive_id: &str,
    active: &[&FmBatchRenamePreviewRow],
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let drive_id_q = drive_id.trim().to_string();
    let active_ids: Vec<String> = active.iter().map(|r| r.id.clone()).collect();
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
                if let Some(node) = db.get_node(id)? {
                    ensure_cloud_node_belongs_to_drive(&node, &drive.drive_id)?;
                }
            }
            Ok((drive, acc))
        })
        .await?;
    let (write_pool, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "批量重命名云端文件").await?;
    let streams =
        crate::gdrive::auto_cloud_write_streams(write_pool.len(), 0).min(active.len().max(1));
    let prepared = prepare_cloud_batch_items(coord, active, &mut out).await?;
    let handles = spawn_cloud_rename_tasks(coord, Arc::new(write_pool), prepared, streams).await?;
    let hints = collect_cloud_rename_results(handles, &mut out).await;
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}
