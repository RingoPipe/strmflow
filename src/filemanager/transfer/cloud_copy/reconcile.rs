use crate::db::CloudTransferDbBatch;
use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::filemanager::transfer::cloud::CloudTransferContext;
use crate::filemanager::types::FmOpResult;
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;

struct UntokenizedCopyFallback<'a> {
    dst_drive_id: &'a str,
    src_drive_id: Option<&'a str>,
    db_batch: CloudTransferDbBatch,
    dst_targets: Vec<CloudNode>,
    deleted_hints: Vec<RcloneRefreshHint>,
}

pub(super) struct CopyBatchMutations {
    pub(super) dst_upserts: Vec<CloudNode>,
    pub(super) dst_resolve_ids: Vec<String>,
    pub(super) dst_targets: Vec<CloudNode>,
    pub(super) dst_mutated_count: usize,
    pub(super) deleted_dir_ids: Vec<String>,
    pub(super) deleted_file_ids: Vec<String>,
    pub(super) deleted_hints: Vec<RcloneRefreshHint>,
}

pub(super) async fn rollback_partial_folder_copy(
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
        .pool()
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
                    return false;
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

pub(super) async fn reconcile_copy_batch_drives(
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
