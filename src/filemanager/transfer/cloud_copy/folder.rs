use super::accounts::filter_cross_drive_copy_accounts;
use super::reconcile::rollback_partial_folder_copy;
use crate::engine::SyncCoordinator;
use crate::filemanager::CloudWritePool;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use std::collections::HashMap;
use std::fmt;

pub(super) struct FolderCopyError {
    pub(super) error: anyhow::Error,
    pub(super) new_root: Option<CloudNode>,
    pub(super) mutated_count: usize,
    pub(super) rolled_back: bool,
}

impl fmt::Display for FolderCopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error)
    }
}

pub(in super::super) struct FolderCopyPool<'a> {
    pub(in super::super) dst_drive_id: &'a str,
    pub(in super::super) write_accts: &'a [GoogleAccount],
    pub(in super::super) pool_key: &'a str,
    pub(in super::super) strategy: PoolScheduleStrategy,
    pub(in super::super) cooldown_secs: u64,
    pub(in super::super) persist_to_db: bool,
}

pub(in super::super) fn partition_ready_folder_level(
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

pub(in super::super) async fn create_cloud_folder_levels(
    coord: &SyncCoordinator,
    pool: &FolderCopyPool<'_>,
    mut remaining_dirs: Vec<CloudNode>,
    max_streams: usize,
    id_map: &mut HashMap<String, String>,
    mutated_count: &mut usize,
) -> Result<()> {
    // Create dirs top-down, parallelizing sibling folders within each level while preserving
    // parent-before-child ordering and safely updating SQLite + id_map on the driver task.
    while !remaining_dirs.is_empty() {
        if coord.is_shutting_down() {
            bail!("服务正在关闭，已中止云端目录复制");
        }
        let (ready, next_round) = partition_ready_folder_level(remaining_dirs, id_map);
        remaining_dirs = next_round;
        if ready.is_empty() {
            bail!(
                "目录层级解析停滞：剩余 {} 个子目录缺少已创建的父目录映射",
                remaining_dirs.len()
            );
        }

        let level_concurrency = max_streams.min(ready.len()).max(1);
        let mut pending = ready.into_iter();
        let make_dir_fut = |(d, mapped_parent): (CloudNode, String)| async move {
            let created = coord
                .gdrive
                .pool()
                .create_folder_pooled(
                    crate::gdrive::PoolCallCtx {
                        candidates: pool.write_accts,
                        pool_key: pool.pool_key,
                        strategy: pool.strategy,
                        cooldown_base_secs: pool.cooldown_secs,
                    },
                    pool.dst_drive_id,
                    &mapped_parent,
                    &d.name,
                )
                .await?;
            Ok::<(String, CloudNode), anyhow::Error>((d.id, created))
        };
        let mut in_flight = FuturesUnordered::new();
        for _ in 0..level_concurrency {
            if let Some(item) = pending.next() {
                in_flight.push(make_dir_fut(item));
            }
        }

        let mut level_created: Vec<(String, CloudNode)> = Vec::new();
        let mut first_err: Option<anyhow::Error> = None;
        let mut shutdown_rx = coord.shutdown_rx();
        loop {
            if coord.is_shutting_down() {
                first_err = Some(anyhow!("服务正在关闭，已中止云端目录复制"));
                break;
            }
            tokio::select! {
                biased;
                _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                    first_err = Some(anyhow!("服务正在关闭，已中止云端目录复制"));
                    break;
                }
                res = in_flight.next() => {
                    let Some(res) = res else {
                        break;
                    };
                    match res {
                        Ok(pair) => {
                            level_created.push(pair);
                            if first_err.is_none() && !coord.is_shutting_down() {
                                if let Some(next_item) = pending.next() {
                                    in_flight.push(make_dir_fut(next_item));
                                }
                            }
                        }
                        Err(e) if first_err.is_none() => first_err = Some(e),
                        Err(_) => {}
                    }
                }
            }
        }
        drop(in_flight);
        drop(pending);
        if !level_created.is_empty() {
            *mutated_count += level_created.len();
            if pool.persist_to_db {
                let nodes_to_upsert: Vec<CloudNode> =
                    level_created.iter().map(|(_, n)| n.clone()).collect();
                let db_res = {
                    let drive_lock = coord.lock_for_drive(pool.dst_drive_id);
                    let _guard = drive_lock.lock().await;
                    coord.db.upsert_nodes_batch(&nodes_to_upsert).await
                };
                match db_res {
                    Ok(()) => {
                        for (src_id, created) in level_created {
                            id_map.insert(src_id, created.id);
                        }
                    }
                    Err(e) if first_err.is_none() => first_err = Some(e),
                    Err(_) => {}
                }
            } else {
                for (src_id, created) in level_created {
                    id_map.insert(src_id, created.id);
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
    }
    Ok(())
}

pub(in super::super) fn build_folder_file_jobs(
    files: Vec<CloudNode>,
    id_map: &HashMap<String, String>,
) -> Result<Vec<(CloudNode, String)>> {
    let mut file_jobs = Vec::with_capacity(files.len());
    for f in files {
        let Some(mapped_parent) = id_map.get(&f.parent_id).cloned() else {
            return Err(anyhow!(
                "文件 '{}' ({}) 的父目录 ({}) 缺少目标目录映射，已中止复制",
                f.name,
                f.id,
                f.parent_id
            ));
        };
        file_jobs.push((f, mapped_parent));
    }
    Ok(file_jobs)
}

async fn copy_cloud_folder_files(
    coord: &SyncCoordinator,
    pool: &FolderCopyPool<'_>,
    file_jobs: Vec<(CloudNode, String)>,
    mutated_count: &mut usize,
) -> Result<()> {
    if file_jobs.is_empty() {
        return Ok(());
    }
    if coord.is_shutting_down() {
        bail!("服务正在关闭，已中止云端目录复制");
    }
    let file_max_streams =
        crate::gdrive::auto_cloud_write_streams(pool.write_accts.len(), 0).max(1);
    let file_concurrency = file_max_streams.min(file_jobs.len()).max(1);
    let mut pending = file_jobs.into_iter();
    let make_copy_fut = |(f, mapped_parent): (CloudNode, String)| async move {
        coord
            .gdrive
            .pool()
            .copy_file_pooled(
                crate::gdrive::PoolCallCtx {
                    candidates: pool.write_accts,
                    pool_key: pool.pool_key,
                    strategy: pool.strategy,
                    cooldown_base_secs: pool.cooldown_secs,
                },
                crate::gdrive::CopyFileRequest {
                    drive_id: pool.dst_drive_id,
                    file_id: &f.id,
                    dst_parent_id: &mapped_parent,
                    new_name: Some(&f.name),
                },
            )
            .await
    };
    let mut in_flight = FuturesUnordered::new();
    for _ in 0..file_concurrency {
        if let Some(job) = pending.next() {
            in_flight.push(make_copy_fut(job));
        }
    }

    let mut copied_nodes: Vec<CloudNode> = Vec::new();
    let mut first_err: Option<anyhow::Error> = None;
    let mut shutdown_rx = coord.shutdown_rx();
    loop {
        if coord.is_shutting_down() {
            first_err = Some(anyhow!("服务正在关闭，已中止云端目录复制"));
            break;
        }
        tokio::select! {
            biased;
            _ = crate::engine::wait_for_shutdown(&mut shutdown_rx) => {
                first_err = Some(anyhow!("服务正在关闭，已中止云端目录复制"));
                break;
            }
            res = in_flight.next() => {
                let Some(res) = res else {
                    break;
                };
                match res {
                    Ok(cf) => {
                        copied_nodes.push(cf);
                        if first_err.is_none() && !coord.is_shutting_down() {
                            if let Some(next_job) = pending.next() {
                                in_flight.push(make_copy_fut(next_job));
                            }
                        }
                    }
                    Err(e) if first_err.is_none() => first_err = Some(e),
                    Err(_) => {}
                }
            }
        }
    }
    drop(in_flight);
    drop(pending);
    if !copied_nodes.is_empty() {
        *mutated_count += copied_nodes.len();
        if pool.persist_to_db {
            let db_res = {
                let drive_lock = coord.lock_for_drive(pool.dst_drive_id);
                let _guard = drive_lock.lock().await;
                coord.db.upsert_nodes_batch(&copied_nodes).await
            };
            if let Err(e) = db_res {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(())
}

pub(super) async fn copy_cloud_folder_recursive_with_pool(
    coord: &SyncCoordinator,
    dst_pool: &CloudWritePool,
    src_folder: &CloudNode,
    dst_parent_id: &str,
) -> std::result::Result<(usize, CloudNode), Box<FolderCopyError>> {
    let pre_root_err = |error: anyhow::Error| {
        Box::new(FolderCopyError {
            error,
            new_root: None,
            mutated_count: 0,
            rolled_back: false,
        })
    };

    if dst_pool.accts.is_empty() {
        return Err(pre_root_err(anyhow!(
            "目标网盘无可用可写账号（主账号已开启只读保护且号池无可用可写账号），无法复制目录"
        )));
    }

    let sub = coord
        .db
        .list_subtree_files_with_rel_path(&src_folder.drive_id, &src_folder.id)
        .await
        .map_err(pre_root_err)?;
    let (dirs, files): (Vec<_>, Vec<_>) = sub.into_iter().map(|(n, _)| n).partition(|n| n.is_dir);

    let file_copy_accts = filter_cross_drive_copy_accounts(
        coord,
        &src_folder.drive_id,
        &dst_pool.drive_id,
        &dst_pool.accts,
    )
    .await
    .map_err(pre_root_err)?;
    if !files.is_empty() && file_copy_accts.is_empty() {
        return Err(pre_root_err(anyhow!(
            "目标网盘写号池中无可用账号具备源网盘 ({}) 读取权限，无法跨盘复制文件",
            src_folder.drive_id
        )));
    }

    let persist_to_db = coord
        .db
        .get_drive(&dst_pool.drive_id)
        .await
        .map_err(pre_root_err)?
        .map(|d| d.start_page_token.trim().is_empty())
        .unwrap_or(false);

    let dir_pool = FolderCopyPool {
        dst_drive_id: &dst_pool.drive_id,
        write_accts: &dst_pool.accts,
        pool_key: &dst_pool.pool_key,
        strategy: dst_pool.strategy,
        cooldown_secs: dst_pool.cooldown_secs,
        persist_to_db,
    };
    let new_root = coord
        .gdrive
        .pool()
        .create_folder_pooled(
            crate::gdrive::PoolCallCtx {
                candidates: dir_pool.write_accts,
                pool_key: dir_pool.pool_key,
                strategy: dir_pool.strategy,
                cooldown_base_secs: dir_pool.cooldown_secs,
            },
            dir_pool.dst_drive_id,
            dst_parent_id,
            &src_folder.name,
        )
        .await
        .map_err(pre_root_err)?;

    let mut mutated_count = 1usize;
    let copy_body: Result<()> = async {
        if persist_to_db {
            let drive_lock = coord.lock_for_drive(&dst_pool.drive_id);
            let _guard = drive_lock.lock().await;
            coord
                .db
                .upsert_nodes_batch(std::slice::from_ref(&new_root))
                .await?;
        }

        let mut id_map: HashMap<String, String> = HashMap::new();
        id_map.insert(src_folder.id.clone(), new_root.id.clone());

        let max_streams = crate::gdrive::auto_cloud_write_streams(dst_pool.accts.len(), 0).max(1);
        create_cloud_folder_levels(
            coord,
            &dir_pool,
            dirs,
            max_streams,
            &mut id_map,
            &mut mutated_count,
        )
        .await?;

        let file_jobs = build_folder_file_jobs(files, &id_map)?;
        let file_pool = FolderCopyPool {
            write_accts: &file_copy_accts,
            ..dir_pool
        };
        copy_cloud_folder_files(coord, &file_pool, file_jobs, &mut mutated_count).await
    }
    .await;

    match copy_body {
        Ok(()) => Ok((mutated_count, new_root)),
        Err(error) => {
            let rolled_back = rollback_partial_folder_copy(
                coord,
                &dst_pool.drive_id,
                &new_root.id,
                persist_to_db,
            )
            .await;
            Err(Box::new(FolderCopyError {
                error,
                new_root: Some(new_root),
                mutated_count,
                rolled_back,
            }))
        }
    }
}

#[cfg(test)]
pub(in super::super) async fn copy_cloud_folder_recursive(
    coord: &SyncCoordinator,
    dst_drive: &crate::models::DriveRecord,
    dst_acc: &GoogleAccount,
    src_folder: &CloudNode,
    dst_parent_id: &str,
) -> Result<(usize, CloudNode)> {
    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(dst_drive, dst_acc, None, false)
        .await;
    let dst_pool = CloudWritePool {
        drive_id: dst_drive.drive_id.clone(),
        accts: w_accts,
        pool_key: w_pkey,
        strategy: w_strat,
        cooldown_secs: w_cd,
    };
    copy_cloud_folder_recursive_with_pool(coord, &dst_pool, src_folder, dst_parent_id)
        .await
        .map_err(|e| e.error)
}
