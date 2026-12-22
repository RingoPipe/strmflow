use super::accounts::filter_cross_drive_copy_accounts;
use super::folder::copy_cloud_folder_recursive_with_pool;
use super::reconcile::{reconcile_copy_batch_drives, CopyBatchMutations};
use crate::engine::SyncCoordinator;
use crate::filemanager::transfer::cloud::CloudTransferContext;
use crate::filemanager::types::FmOpResult;
use crate::filemanager::CloudWritePool;
use crate::integrations::RcloneRefreshHint;
use crate::models::{CloudNode, GoogleAccount};
use futures::stream::{self, StreamExt};
use std::collections::HashMap;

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
                .pool()
                .copy_file_pooled(
                    crate::gdrive::PoolCallCtx {
                        candidates: &accts,
                        pool_key: &ctx.dst_write_pool.pool_key,
                        strategy: ctx.dst_write_pool.strategy,
                        cooldown_base_secs: ctx.dst_write_pool.cooldown_secs,
                    },
                    crate::gdrive::CopyFileRequest {
                        drive_id: &ctx.dst_drive.drive_id,
                        file_id: &node.id,
                        dst_parent_id: &ctx.dst_fid,
                        new_name: Some(&node.name),
                    },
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
                .pool()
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

pub(in super::super) async fn copy_cloud_items_batch(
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
                let rollback_note = match (err.new_root, err.rolled_back) {
                    (Some(_), true) => "（已回滚部分目标目录）",
                    (Some(new_root), false) => {
                        coord.emit_log(
                            "WARN",
                            "FileManagerTransfer",
                            format!(
                                "复制目录 '{}' 中断且未能回滚目标目录 {}，已记录 {} 项变更用于同步追平",
                                dir_node.name, new_root.id, err.mutated_count
                            ),
                        );
                        dst_resolve_ids.push(new_root.id.clone());
                        dst_targets.push(new_root);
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
