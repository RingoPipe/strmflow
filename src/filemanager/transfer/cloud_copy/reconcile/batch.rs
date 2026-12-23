use super::fallback::{commit_untokenized_copy_batch, UntokenizedCopyFallback};
use crate::db::CloudTransferDbBatch;
use crate::engine::{ReconcileOutcome, SyncCoordinator};
use crate::filemanager::transfer::cloud::CloudTransferContext;
use crate::filemanager::types::FmOpResult;
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;

pub(in super::super) struct CopyBatchMutations {
    pub(in super::super) dst_upserts: Vec<CloudNode>,
    pub(in super::super) dst_resolve_ids: Vec<String>,
    pub(in super::super) dst_targets: Vec<CloudNode>,
    pub(in super::super) dst_mutated_count: usize,
    pub(in super::super) deleted_dir_ids: Vec<String>,
    pub(in super::super) deleted_file_ids: Vec<String>,
    pub(in super::super) deleted_hints: Vec<RcloneRefreshHint>,
}

pub(in super::super) async fn reconcile_copy_batch_drives(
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
