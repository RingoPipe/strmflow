use super::super::types::FmOpResult;
use super::cloud::CloudTransferContext;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, DriveRecord, GoogleAccount, PoolScheduleStrategy};
use anyhow::{bail, Result};
use futures::stream::{self, StreamExt};
use std::collections::HashMap;

struct FolderCopyPool<'a> {
    dst_drive_id: &'a str,
    write_accts: &'a [GoogleAccount],
    pool_key: &'a str,
    strategy: PoolScheduleStrategy,
    cooldown_secs: u64,
}

pub(super) fn filter_accounts_by_source_roles(
    w_accts: &[GoogleAccount],
    src_role_map: &HashMap<String, crate::models::AccountDriveRole>,
) -> Vec<GoogleAccount> {
    w_accts
        .iter()
        .filter(|acc| match src_role_map.get(&acc.id) {
            Some(r) if r.role != "error" => r.can_read,
            _ => true,
        })
        .cloned()
        .collect()
}

async fn filter_cross_drive_copy_accounts(
    coord: &SyncCoordinator,
    src_drive_id: &str,
    dst_drive_id: &str,
    w_accts: &[GoogleAccount],
) -> Vec<GoogleAccount> {
    if src_drive_id == dst_drive_id {
        return w_accts.to_vec();
    }
    // For cross-drive copies, filter file-copy candidates by cached source-drive read roles
    // (allowing unprobed accounts or transient probe errors, blocking definitive !can_read roles).
    let src_role_map = coord
        .db
        .list_account_drive_roles_for_drive(src_drive_id)
        .await
        .unwrap_or_default();
    filter_accounts_by_source_roles(w_accts, &src_role_map)
}

pub(super) fn partition_ready_folder_level(
    remaining_dirs: Vec<CloudNode>,
    id_map: &HashMap<String, String>,
) -> (Vec<(CloudNode, String)>, Vec<CloudNode>) {
    let mut ready = Vec::new();
    let mut next_round = Vec::new();
    for d in remaining_dirs {
        if let Some(mapped_parent) = id_map.get(&d.parent_id).cloned() {
            ready.push((d, mapped_parent));
        } else {
            next_round.push(d);
        }
    }
    (ready, next_round)
}

async fn create_cloud_folder_levels(
    coord: &SyncCoordinator,
    pool: &FolderCopyPool<'_>,
    mut remaining_dirs: Vec<CloudNode>,
    max_streams: usize,
    id_map: &mut HashMap<String, String>,
) -> Result<usize> {
    let mut created_count = 0usize;
    // Create dirs top-down, parallelizing sibling folders within each level while preserving
    // parent-before-child ordering and safely updating SQLite + id_map on the driver task.
    for _ in 0..32 {
        if remaining_dirs.is_empty() {
            break;
        }
        let (ready, next_round) = partition_ready_folder_level(remaining_dirs, id_map);
        remaining_dirs = next_round;
        if ready.is_empty() {
            break;
        }

        let level_concurrency = max_streams.min(ready.len()).max(1);
        let mut level_stream = stream::iter(ready)
            .map(|(d, mapped_parent)| async move {
                let created = coord
                    .gdrive
                    .create_folder_pooled(
                        pool.write_accts,
                        pool.pool_key,
                        pool.strategy,
                        pool.cooldown_secs,
                        pool.dst_drive_id,
                        &mapped_parent,
                        &d.name,
                    )
                    .await?;
                Ok::<(String, CloudNode), anyhow::Error>((d.id, created))
            })
            .buffer_unordered(level_concurrency);

        let mut level_created: Vec<(String, CloudNode)> = Vec::new();
        let mut first_err: Option<anyhow::Error> = None;
        while let Some(res) = level_stream.next().await {
            match res {
                Ok(pair) => level_created.push(pair),
                Err(e) if first_err.is_none() => first_err = Some(e),
                Err(_) => {}
            }
        }
        if !level_created.is_empty() {
            let nodes_to_upsert: Vec<CloudNode> =
                level_created.iter().map(|(_, n)| n.clone()).collect();
            match coord.db.upsert_nodes_batch(&nodes_to_upsert).await {
                Ok(()) => {
                    created_count += level_created.len();
                    for (src_id, created) in level_created {
                        id_map.insert(src_id, created.id);
                    }
                }
                Err(e) if first_err.is_none() => first_err = Some(e),
                Err(_) => {}
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
    }
    Ok(created_count)
}

async fn copy_cloud_folder_files(
    coord: &SyncCoordinator,
    pool: &FolderCopyPool<'_>,
    file_jobs: Vec<(CloudNode, String)>,
) -> Result<usize> {
    if file_jobs.is_empty() {
        return Ok(0);
    }
    let file_max_streams =
        crate::gdrive::auto_cloud_write_streams(pool.write_accts.len(), 0).max(1);
    let file_concurrency = file_max_streams.min(file_jobs.len()).max(1);
    let mut file_stream = stream::iter(file_jobs)
        .map(|(f, mapped_parent)| async move {
            coord
                .gdrive
                .copy_file_pooled(
                    pool.write_accts,
                    pool.pool_key,
                    pool.strategy,
                    pool.cooldown_secs,
                    pool.dst_drive_id,
                    &f.id,
                    &mapped_parent,
                    Some(&f.name),
                )
                .await
        })
        .buffer_unordered(file_concurrency);

    let mut copied_nodes: Vec<CloudNode> = Vec::new();
    let mut first_err: Option<anyhow::Error> = None;
    while let Some(res) = file_stream.next().await {
        match res {
            Ok(cf) => copied_nodes.push(cf),
            Err(e) if first_err.is_none() => first_err = Some(e),
            Err(_) => {}
        }
    }
    let mut copied = 0usize;
    if !copied_nodes.is_empty() {
        match coord.db.upsert_nodes_batch(&copied_nodes).await {
            Ok(()) => copied = copied_nodes.len(),
            Err(e) if first_err.is_none() => first_err = Some(e),
            Err(_) => {}
        }
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(copied)
}

pub(super) async fn copy_cloud_folder_recursive(
    coord: &SyncCoordinator,
    dst_drive: &DriveRecord,
    dst_acc: &GoogleAccount,
    src_folder: &CloudNode,
    dst_parent_id: &str,
) -> Result<(usize, CloudNode)> {
    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(dst_drive, dst_acc, None, false)
        .await;
    if w_accts.is_empty() {
        bail!("目标网盘无可用可写账号（主账号已开启只读保护且号池无可用可写账号），无法复制目录");
    }

    let sub = coord
        .db
        .list_subtree_files_with_rel_path(&src_folder.drive_id, &src_folder.id)
        .await?;
    let (dirs, files): (Vec<_>, Vec<_>) = sub.into_iter().map(|(n, _)| n).partition(|n| n.is_dir);

    let file_copy_accts = filter_cross_drive_copy_accounts(
        coord,
        &src_folder.drive_id,
        &dst_drive.drive_id,
        &w_accts,
    )
    .await;
    if !files.is_empty() && file_copy_accts.is_empty() {
        bail!(
            "目标网盘写号池中无可用账号具备源网盘 ({}) 读取权限，无法跨盘复制文件",
            src_folder.drive_id
        );
    }

    let dir_pool = FolderCopyPool {
        dst_drive_id: &dst_drive.drive_id,
        write_accts: &w_accts,
        pool_key: &w_pkey,
        strategy: w_strat,
        cooldown_secs: w_cd,
    };
    let new_root = coord
        .gdrive
        .create_folder_pooled(
            dir_pool.write_accts,
            dir_pool.pool_key,
            dir_pool.strategy,
            dir_pool.cooldown_secs,
            dir_pool.dst_drive_id,
            dst_parent_id,
            &src_folder.name,
        )
        .await?;
    coord.db.upsert_node(&new_root).await?;

    let mut id_map: HashMap<String, String> = HashMap::new();
    id_map.insert(src_folder.id.clone(), new_root.id.clone());

    let max_streams = crate::gdrive::auto_cloud_write_streams(w_accts.len(), 0).max(1);
    let mut copied = 1usize;
    copied += create_cloud_folder_levels(coord, &dir_pool, dirs, max_streams, &mut id_map).await?;

    let file_jobs: Vec<(CloudNode, String)> = files
        .into_iter()
        .take(300)
        .filter_map(|f| {
            id_map
                .get(&f.parent_id)
                .cloned()
                .map(|mapped_parent| (f, mapped_parent))
        })
        .collect();
    let file_pool = FolderCopyPool {
        write_accts: &file_copy_accts,
        ..dir_pool
    };
    copied += copy_cloud_folder_files(coord, &file_pool, file_jobs).await?;

    Ok((copied, new_root))
}

pub(super) async fn copy_cloud_item(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    node: &CloudNode,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    if node.is_dir {
        match copy_cloud_folder_recursive(coord, &ctx.dst_drive, &ctx.dst_acc, node, &ctx.dst_fid)
            .await
        {
            Ok((copied_cnt, new_root)) => {
                if let Ok(Some(np)) = coord.db.resolve_node_path(&new_root.id).await {
                    hints.push(RcloneRefreshHint {
                        path: np,
                        is_dir: true,
                        is_deleted: false,
                    });
                }
                out.succeeded += 1;
                out.messages
                    .push(format!("已复制目录 {} ({} 项)", node.name, copied_cnt));
                if let Some(ref trash_acc) = ctx.src_trash_acc {
                    let _ = coord.gdrive.trash_file(trash_acc, &node.id).await;
                    let _ = coord.db.delete_node_subtree(&node.id).await;
                }
            }
            Err(e) => {
                out.failed += 1;
                out.errors
                    .push(format!("复制目录 '{}' 失败: {}", node.name, e));
            }
        }
        return;
    }

    match coord
        .gdrive
        .copy_file(
            &ctx.dst_write_acc,
            &ctx.dst_drive.drive_id,
            &node.id,
            &ctx.dst_fid,
            Some(&node.name),
        )
        .await
    {
        Ok(copied) => {
            let copied_for_db = copied.clone();
            let np_opt = coord
                .db
                .run_blocking_write(move |db| {
                    let _ = db.upsert_node(&copied_for_db);
                    Ok(db.resolve_node_path(&copied_for_db.id).ok().flatten())
                })
                .await
                .ok()
                .flatten();
            if let Some(np) = np_opt {
                hints.push(RcloneRefreshHint {
                    path: np,
                    is_dir: false,
                    is_deleted: false,
                });
            }
            if let Some(ref trash_acc) = ctx.src_trash_acc {
                let _ = coord.gdrive.trash_file(trash_acc, &node.id).await;
                let _ = coord.db.delete_single_node(&node.id).await;
            }
            out.succeeded += 1;
            out.messages.push(format!("已复制 {}", node.name));
        }
        Err(e) => {
            out.failed += 1;
            out.errors.push(format!("复制 '{}' 失败: {}", node.name, e));
        }
    }
}
