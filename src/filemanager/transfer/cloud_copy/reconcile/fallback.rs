use crate::db::CloudTransferDbBatch;
use crate::engine::SyncCoordinator;
use crate::filemanager::types::FmOpResult;
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;

pub(super) struct UntokenizedCopyFallback<'a> {
    pub(super) dst_drive_id: &'a str,
    pub(super) src_drive_id: Option<&'a str>,
    pub(super) db_batch: CloudTransferDbBatch,
    pub(super) dst_targets: Vec<CloudNode>,
    pub(super) deleted_hints: Vec<RcloneRefreshHint>,
}

pub(super) async fn commit_untokenized_copy_batch(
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
