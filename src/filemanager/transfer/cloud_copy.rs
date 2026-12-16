use super::super::types::FmOpResult;
use super::super::CloudWritePool;
use super::cloud::CloudTransferContext;
use crate::db::CloudTransferDbBatch;
use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, GoogleAccount, PoolScheduleStrategy};
use anyhow::{anyhow, bail, Result};
use futures::stream::{self, StreamExt};
use std::collections::HashMap;
use std::fmt;

pub(super) struct FolderCopyError {
    pub(super) error: anyhow::Error,
    pub(super) new_root_id: Option<String>,
    pub(super) mutated_count: usize,
    pub(super) rolled_back: bool,
}

impl fmt::Display for FolderCopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.error)
    }
}

struct TrashCandidate {
    node: CloudNode,
    old_path: Option<String>,
    success_msg: String,
}

struct SourceTrashOutcome {
    deleted_dir_ids: Vec<String>,
    deleted_file_ids: Vec<String>,
    deleted_hints: Vec<RcloneRefreshHint>,
    succeeded_messages: Vec<String>,
    errors: Vec<String>,
}

pub(super) struct FolderCopyPool<'a> {
    pub(super) dst_drive_id: &'a str,
    pub(super) write_accts: &'a [GoogleAccount],
    pub(super) pool_key: &'a str,
    pub(super) strategy: PoolScheduleStrategy,
    pub(super) cooldown_secs: u64,
    pub(super) persist_to_db: bool,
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
) -> Result<Vec<GoogleAccount>> {
    if src_drive_id == dst_drive_id {
        return Ok(w_accts.to_vec());
    }
    // For cross-drive copies, filter file-copy candidates by cached source-drive read roles
    // (allowing unprobed accounts or transient probe errors, blocking definitive !can_read roles).
    let src_role_map = coord
        .db
        .list_account_drive_roles_for_drive(src_drive_id)
        .await?;
    Ok(filter_accounts_by_source_roles(w_accts, &src_role_map))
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

pub(super) async fn create_cloud_folder_levels(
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
        let (ready, next_round) = partition_ready_folder_level(remaining_dirs, id_map);
        remaining_dirs = next_round;
        if ready.is_empty() {
            bail!(
                "目录层级解析停滞：剩余 {} 个子目录缺少已创建的父目录映射",
                remaining_dirs.len()
            );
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

pub(super) fn build_folder_file_jobs(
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

async fn rollback_partial_folder_copy(
    coord: &SyncCoordinator,
    dst_drive_id: &str,
    new_root_id: &str,
    persist_to_db: bool,
) -> bool {
    let dst_drive_id_q = dst_drive_id.to_string();
    let drive_and_acc = coord
        .db
        .run_blocking(move |db| {
            let Some(drive) = db.get_drive(&dst_drive_id_q)? else {
                return Ok(None);
            };
            let Some(acc) = db.get_account(&drive.account_id)? else {
                return Ok(None);
            };
            Ok(Some((drive, acc)))
        })
        .await;
    let Ok(Some((dst_drive, dst_acc))) = drive_and_acc else {
        return false;
    };

    let (trash_accts, pool_key, strategy, cooldown_secs) = coord
        .resolve_drive_write_pool(&dst_drive, &dst_acc, None, true)
        .await;
    if trash_accts.is_empty() {
        coord.emit_log(
            "WARN",
            "FileManagerTransfer",
            format!(
                "目录复制中断，目标网盘 '{}' 无可回收权限账号，跳过回滚临时目录 {}",
                dst_drive.drive_name, new_root_id
            ),
        );
        return false;
    }

    match coord
        .gdrive
        .trash_file_pooled(
            &trash_accts,
            &pool_key,
            strategy,
            cooldown_secs,
            dst_drive_id,
            new_root_id,
        )
        .await
    {
        Ok(()) => {
            if persist_to_db {
                let db_batch = CloudTransferDbBatch {
                    deleted_dir_ids: vec![new_root_id.to_string()],
                    refresh_drive_ids: vec![dst_drive_id.to_string()],
                    ..Default::default()
                };
                let drive_lock = coord.lock_for_drive(dst_drive_id);
                let _guard = drive_lock.lock().await;
                if let Err(e) = coord.db.commit_cloud_transfer_batch(db_batch).await {
                    coord.emit_log(
                        "WARN",
                        "FileManagerTransfer",
                        format!("回滚后清理本地目录树 {} 失败: {}", new_root_id, e),
                    );
                }
            }
            true
        }
        Err(e) => {
            coord.emit_log(
                "WARN",
                "FileManagerTransfer",
                format!(
                    "目录复制中断后回滚目标目录 {} 失败，保留已写入状态等待同步追平: {}",
                    new_root_id, e
                ),
            );
            false
        }
    }
}

pub(super) async fn copy_cloud_folder_recursive_with_pool(
    coord: &SyncCoordinator,
    dst_pool: &CloudWritePool,
    src_folder: &CloudNode,
    dst_parent_id: &str,
) -> std::result::Result<(usize, CloudNode), FolderCopyError> {
    let pre_root_err = |error: anyhow::Error| FolderCopyError {
        error,
        new_root_id: None,
        mutated_count: 0,
        rolled_back: false,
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
        .create_folder_pooled(
            dir_pool.write_accts,
            dir_pool.pool_key,
            dir_pool.strategy,
            dir_pool.cooldown_secs,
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
            Err(FolderCopyError {
                error,
                new_root_id: Some(new_root.id),
                mutated_count,
                rolled_back,
            })
        }
    }
}

#[cfg(test)]
pub(super) async fn copy_cloud_folder_recursive(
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

async fn copy_top_level_files_pooled(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    file_jobs: Vec<(CloudNode, Option<String>)>,
    out: &mut FmOpResult,
) -> Vec<(CloudNode, Option<String>, CloudNode)> {
    if file_jobs.is_empty() {
        return Vec::new();
    }

    let mut accts_by_src_drive: HashMap<String, Vec<GoogleAccount>> = HashMap::new();
    for (node, _) in &file_jobs {
        if accts_by_src_drive.contains_key(&node.drive_id) {
            continue;
        }
        let filtered = match filter_cross_drive_copy_accounts(
            coord,
            &node.drive_id,
            &ctx.dst_drive.drive_id,
            &ctx.dst_write_pool.accts,
        )
        .await
        {
            Ok(accts) => accts,
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!(
                    "查询源网盘 ({}) 账号权限失败: {}",
                    node.drive_id, e
                ));
                Vec::new()
            }
        };
        accts_by_src_drive.insert(node.drive_id.clone(), filtered);
    }

    let mut runnable: Vec<(CloudNode, Option<String>, Vec<GoogleAccount>)> =
        Vec::with_capacity(file_jobs.len());
    let mut max_pool_len = 1usize;
    for (node, old_p) in file_jobs {
        let accts = accts_by_src_drive
            .get(&node.drive_id)
            .cloned()
            .unwrap_or_default();
        if accts.is_empty() {
            out.failed += 1;
            out.errors.push(format!(
                "复制 '{}' 失败: 目标网盘写号池中无可用账号具备源网盘 ({}) 读取权限，无法跨盘复制文件",
                node.name, node.drive_id
            ));
            continue;
        }
        max_pool_len = max_pool_len.max(accts.len());
        runnable.push((node, old_p, accts));
    }
    if runnable.is_empty() {
        return Vec::new();
    }

    let max_streams = crate::gdrive::auto_cloud_write_streams(max_pool_len, 0).max(1);
    let concurrency = max_streams.min(runnable.len()).max(1);
    let mut copy_stream = stream::iter(runnable)
        .map(|(node, old_p, accts)| async move {
            match coord
                .gdrive
                .copy_file_pooled(
                    &accts,
                    &ctx.dst_write_pool.pool_key,
                    ctx.dst_write_pool.strategy,
                    ctx.dst_write_pool.cooldown_secs,
                    &ctx.dst_drive.drive_id,
                    &node.id,
                    &ctx.dst_fid,
                    Some(&node.name),
                )
                .await
            {
                Ok(copied) => Ok((node, old_p, copied)),
                Err(e) => Err(format!("复制 '{}' 失败: {}", node.name, e)),
            }
        })
        .buffer_unordered(concurrency);

    let mut succeeded = Vec::new();
    while let Some(res) = copy_stream.next().await {
        match res {
            Ok(item) => succeeded.push(item),
            Err(e) => {
                out.failed += 1;
                out.errors.push(e);
            }
        }
    }
    succeeded
}

async fn trash_copied_sources_pooled(
    coord: &SyncCoordinator,
    trash_pool: &CloudWritePool,
    candidates: Vec<TrashCandidate>,
) -> SourceTrashOutcome {
    if candidates.is_empty() {
        return SourceTrashOutcome {
            deleted_dir_ids: Vec::new(),
            deleted_file_ids: Vec::new(),
            deleted_hints: Vec::new(),
            succeeded_messages: Vec::new(),
            errors: Vec::new(),
        };
    }
    let max_streams = crate::gdrive::auto_cloud_write_streams(trash_pool.accts.len(), 0).max(1);
    let concurrency = max_streams.min(candidates.len()).max(1);
    let mut trash_stream = stream::iter(candidates)
        .map(|candidate| async move {
            let res = coord
                .gdrive
                .trash_file_pooled(
                    &trash_pool.accts,
                    &trash_pool.pool_key,
                    trash_pool.strategy,
                    trash_pool.cooldown_secs,
                    &trash_pool.drive_id,
                    &candidate.node.id,
                )
                .await;
            (res, candidate)
        })
        .buffer_unordered(concurrency);

    let mut deleted_dir_ids = Vec::new();
    let mut deleted_file_ids = Vec::new();
    let mut deleted_hints = Vec::new();
    let mut succeeded_messages = Vec::new();
    let mut errors = Vec::new();
    while let Some((res, candidate)) = trash_stream.next().await {
        match res {
            Ok(()) => {
                if candidate.node.is_dir {
                    deleted_dir_ids.push(candidate.node.id.clone());
                } else {
                    deleted_file_ids.push(candidate.node.id.clone());
                }
                if let Some(op) = candidate.old_path {
                    deleted_hints.push(RcloneRefreshHint {
                        path: op,
                        is_dir: candidate.node.is_dir,
                        is_deleted: true,
                    });
                }
                succeeded_messages.push(candidate.success_msg);
            }
            Err(e) => {
                errors.push(format!(
                    "已复制 '{}' 到目标网盘，但回收源项目失败: {}",
                    candidate.node.name, e
                ));
            }
        }
    }
    SourceTrashOutcome {
        deleted_dir_ids,
        deleted_file_ids,
        deleted_hints,
        succeeded_messages,
        errors,
    }
}

struct UntokenizedCopyFallback<'a> {
    dst_drive_id: &'a str,
    src_drive_id: Option<&'a str>,
    db_batch: CloudTransferDbBatch,
    dst_targets: Vec<CloudNode>,
    deleted_hints: Vec<RcloneRefreshHint>,
}

async fn commit_untokenized_copy_batch(
    coord: &SyncCoordinator,
    fallback: UntokenizedCopyFallback<'_>,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    if fallback.db_batch.is_empty() {
        return;
    }
    // Acquire drive_locks in deterministic lexicographical order when updating two untokenized
    // drives in a single SQLite transaction to prevent AB-BA deadlocks.
    let db_res = match fallback.src_drive_id {
        Some(src_id) if src_id != fallback.dst_drive_id => {
            let (first_id, second_id) = if fallback.dst_drive_id < src_id {
                (fallback.dst_drive_id, src_id)
            } else {
                (src_id, fallback.dst_drive_id)
            };
            let first_lock = coord.lock_for_drive(first_id);
            let second_lock = coord.lock_for_drive(second_id);
            let _first_guard = first_lock.lock().await;
            let _second_guard = second_lock.lock().await;
            coord
                .db
                .commit_cloud_transfer_batch(fallback.db_batch)
                .await
        }
        _ => {
            let drive_lock = coord.lock_for_drive(fallback.dst_drive_id);
            let _guard = drive_lock.lock().await;
            coord
                .db
                .commit_cloud_transfer_batch(fallback.db_batch)
                .await
        }
    };
    match db_res {
        Ok(mut resolved_paths) => {
            for node in fallback.dst_targets {
                if let Some(path) = resolved_paths.remove(&node.id).flatten() {
                    hints.push(RcloneRefreshHint {
                        path,
                        is_dir: node.is_dir,
                        is_deleted: false,
                    });
                }
            }
            hints.extend(fallback.deleted_hints);
        }
        Err(e) => {
            out.errors.push(format!("更新本地目录树失败: {}", e));
        }
    }
}

struct CopyBatchMutations {
    dst_upserts: Vec<CloudNode>,
    dst_resolve_ids: Vec<String>,
    dst_targets: Vec<CloudNode>,
    dst_mutated_count: usize,
    deleted_dir_ids: Vec<String>,
    deleted_file_ids: Vec<String>,
    deleted_hints: Vec<RcloneRefreshHint>,
}

async fn reconcile_copy_batch_drives(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    mutations: CopyBatchMutations,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    let src_deleted_count = mutations.deleted_dir_ids.len() + mutations.deleted_file_ids.len();
    let src_drive_id = ctx
        .src_trash_pool
        .as_ref()
        .filter(|_| src_deleted_count > 0)
        .map(|p| p.drive_id.as_str());
    let same_drive_delete = src_drive_id.is_some_and(|sid| sid == ctx.dst_drive.drive_id);

    let dst_needs_fallback =
        if mutations.dst_mutated_count > 0 || (same_drive_delete && src_deleted_count > 0) {
            let total_dst_ops = mutations.dst_mutated_count
                + if same_drive_delete {
                    src_deleted_count
                } else {
                    0
                };
            match coord
                .reconcile_drive_after_cloud_mutation(
                    &ctx.dst_drive.drive_id,
                    "FileManagerTransfer",
                    total_dst_ops,
                )
                .await
            {
                Ok(
                    ReconcileOutcome::Committed
                    | ReconcileOutcome::Deferred
                    | ReconcileOutcome::FallbackRequired,
                ) => false,
                Ok(ReconcileOutcome::Untokenized) => true,
                Err(e) => {
                    out.errors
                        .push(format!("复制后目标网盘同步追平失败: {}", e));
                    false
                }
            }
        } else {
            false
        };

    let src_needs_fallback = if let Some(sid) = src_drive_id.filter(|_| !same_drive_delete) {
        match coord
            .reconcile_drive_after_cloud_mutation(sid, "FileManagerMoveDelete", src_deleted_count)
            .await
        {
            Ok(
                ReconcileOutcome::Committed
                | ReconcileOutcome::Deferred
                | ReconcileOutcome::FallbackRequired,
            ) => false,
            Ok(ReconcileOutcome::Untokenized) => true,
            Err(e) => {
                out.errors.push(format!("移动后源网盘同步追平失败: {}", e));
                false
            }
        }
    } else {
        false
    };

    if !dst_needs_fallback && !src_needs_fallback {
        return;
    }

    let mut db_batch = CloudTransferDbBatch::default();
    let fallback_dst_targets = if dst_needs_fallback {
        db_batch.upserts = mutations.dst_upserts;
        db_batch.resolve_path_ids = mutations.dst_resolve_ids;
        if !mutations.dst_targets.is_empty() || mutations.dst_mutated_count > 0 {
            db_batch
                .refresh_drive_ids
                .push(ctx.dst_drive.drive_id.clone());
        }
        mutations.dst_targets
    } else {
        Vec::new()
    };
    let fallback_deleted_hints = if src_needs_fallback || (same_drive_delete && dst_needs_fallback)
    {
        db_batch.deleted_dir_ids = mutations.deleted_dir_ids;
        db_batch.deleted_file_ids = mutations.deleted_file_ids;
        if let Some(sid) = src_drive_id {
            if !db_batch.refresh_drive_ids.iter().any(|d| d == sid) {
                db_batch.refresh_drive_ids.push(sid.to_string());
            }
        }
        mutations.deleted_hints
    } else {
        Vec::new()
    };

    let lock_primary = if dst_needs_fallback {
        ctx.dst_drive.drive_id.as_str()
    } else {
        src_drive_id.unwrap_or(ctx.dst_drive.drive_id.as_str())
    };
    let lock_secondary = if dst_needs_fallback && src_needs_fallback {
        src_drive_id
    } else {
        None
    };
    commit_untokenized_copy_batch(
        coord,
        UntokenizedCopyFallback {
            dst_drive_id: lock_primary,
            src_drive_id: lock_secondary,
            db_batch,
            dst_targets: fallback_dst_targets,
            deleted_hints: fallback_deleted_hints,
        },
        hints,
        out,
    )
    .await;
}

pub(super) async fn copy_cloud_items_batch(
    coord: &SyncCoordinator,
    ctx: &CloudTransferContext,
    item_ids: &[String],
    nodes_map: &HashMap<String, (CloudNode, Option<String>)>,
    hints: &mut Vec<RcloneRefreshHint>,
    out: &mut FmOpResult,
) {
    let mut dir_jobs: Vec<(CloudNode, Option<String>)> = Vec::new();
    let mut file_jobs: Vec<(CloudNode, Option<String>)> = Vec::new();
    for id in item_ids {
        let clean_id = id.trim();
        let Some((node, old_p)) = nodes_map.get(clean_id) else {
            out.failed += 1;
            out.errors.push(format!("未找到云端节点 {}", clean_id));
            continue;
        };
        if node.is_dir {
            dir_jobs.push((node.clone(), old_p.clone()));
        } else {
            file_jobs.push((node.clone(), old_p.clone()));
        }
    }

    let mut dst_upserts: Vec<CloudNode> = Vec::new();
    let mut dst_resolve_ids: Vec<String> = Vec::new();
    let mut dst_targets: Vec<CloudNode> = Vec::new();
    let mut dst_mutated_count: usize = 0;
    let mut trash_candidates: Vec<TrashCandidate> = Vec::new();

    let copied_files = copy_top_level_files_pooled(coord, ctx, file_jobs, out).await;
    for (src_node, old_p, copied) in copied_files {
        dst_targets.push(copied.clone());
        dst_resolve_ids.push(copied.id.clone());
        dst_upserts.push(copied);
        dst_mutated_count += 1;
        let success_msg = format!("已复制 {}", src_node.name);
        if ctx.src_trash_pool.is_some() {
            trash_candidates.push(TrashCandidate {
                node: src_node,
                old_path: old_p,
                success_msg,
            });
        } else {
            out.succeeded += 1;
            out.messages.push(success_msg);
        }
    }

    for (dir_node, old_p) in dir_jobs {
        match copy_cloud_folder_recursive_with_pool(
            coord,
            &ctx.dst_write_pool,
            &dir_node,
            &ctx.dst_fid,
        )
        .await
        {
            Ok((copied_cnt, new_root)) => {
                dst_resolve_ids.push(new_root.id.clone());
                dst_targets.push(new_root);
                dst_mutated_count += copied_cnt;
                let success_msg = format!("已复制目录 {} ({} 项)", dir_node.name, copied_cnt);
                if ctx.src_trash_pool.is_some() {
                    trash_candidates.push(TrashCandidate {
                        node: dir_node,
                        old_path: old_p,
                        success_msg,
                    });
                } else {
                    out.succeeded += 1;
                    out.messages.push(success_msg);
                }
            }
            Err(err) => {
                dst_mutated_count += err.mutated_count;
                out.failed += 1;
                let rollback_note = match (&err.new_root_id, err.rolled_back) {
                    (Some(_), true) => "（已回滚部分目标目录）",
                    (Some(root_id), false) => {
                        coord.emit_log(
                            "WARN",
                            "FileManagerTransfer",
                            format!(
                                "复制目录 '{}' 中断且未能回滚目标目录 {}，已记录 {} 项变更用于同步追平",
                                dir_node.name, root_id, err.mutated_count
                            ),
                        );
                        "（部分目标目录未能回滚，将尝试同步追平）"
                    }
                    (None, _) => "",
                };
                out.errors.push(format!(
                    "复制目录 '{}' 失败{}: {}",
                    dir_node.name, rollback_note, err.error
                ));
            }
        }
    }

    let trash_outcome = if let Some(ref trash_pool) = ctx.src_trash_pool {
        trash_copied_sources_pooled(coord, trash_pool, trash_candidates).await
    } else {
        SourceTrashOutcome {
            deleted_dir_ids: Vec::new(),
            deleted_file_ids: Vec::new(),
            deleted_hints: Vec::new(),
            succeeded_messages: Vec::new(),
            errors: Vec::new(),
        }
    };
    out.succeeded += trash_outcome.succeeded_messages.len();
    out.messages.extend(trash_outcome.succeeded_messages);
    out.failed += trash_outcome.errors.len();
    out.errors.extend(trash_outcome.errors);

    reconcile_copy_batch_drives(
        coord,
        ctx,
        CopyBatchMutations {
            dst_upserts,
            dst_resolve_ids,
            dst_targets,
            dst_mutated_count,
            deleted_dir_ids: trash_outcome.deleted_dir_ids,
            deleted_file_ids: trash_outcome.deleted_file_ids,
            deleted_hints: trash_outcome.deleted_hints,
        },
        hints,
        out,
    )
    .await;
}
