use crate::engine::SyncCoordinator;
use crate::filemanager::CloudWritePool;
use crate::integrations::RcloneRefreshHint;
use crate::models::CloudNode;
use futures::stream::{self, StreamExt};

pub(super) struct TrashCandidate {
    pub(super) node: CloudNode,
    pub(super) old_path: Option<String>,
    pub(super) success_msg: String,
}

#[derive(Default)]
pub(super) struct SourceTrashOutcome {
    pub(super) deleted_dir_ids: Vec<String>,
    pub(super) deleted_file_ids: Vec<String>,
    pub(super) deleted_hints: Vec<RcloneRefreshHint>,
    pub(super) trashed_items: Vec<(CloudNode, Option<String>)>,
    pub(super) succeeded_messages: Vec<String>,
    pub(super) errors: Vec<String>,
}

pub(super) async fn trash_copied_sources_pooled(
    coord: &SyncCoordinator,
    trash_pool: &CloudWritePool,
    candidates: Vec<TrashCandidate>,
) -> SourceTrashOutcome {
    if candidates.is_empty() {
        return SourceTrashOutcome::default();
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

    let mut outcome = SourceTrashOutcome::default();
    while let Some((res, candidate)) = trash_stream.next().await {
        match res {
            Ok(()) => {
                if candidate.node.is_dir {
                    outcome.deleted_dir_ids.push(candidate.node.id.clone());
                } else {
                    outcome.deleted_file_ids.push(candidate.node.id.clone());
                }
                if let Some(op) = candidate.old_path.clone() {
                    outcome.deleted_hints.push(RcloneRefreshHint {
                        path: op,
                        is_dir: candidate.node.is_dir,
                        is_deleted: true,
                    });
                }
                outcome
                    .trashed_items
                    .push((candidate.node, candidate.old_path));
                outcome.succeeded_messages.push(candidate.success_msg);
            }
            Err(e) => {
                outcome.errors.push(format!(
                    "已复制 '{}' 到目标网盘，但回收源项目失败: {}",
                    candidate.node.name, e
                ));
            }
        }
    }
    outcome
}
