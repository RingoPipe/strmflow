mod cloud;
mod local;
mod rules;
mod template;

#[cfg(test)]
mod tests;

pub use local::{recover_local_batch_rename_journals, RenameJournalRecoveryReport};
pub(crate) use rules::parse_episode_parts;
pub(super) use rules::VIDEO_EXTS;
pub use rules::{classify_media_kind, compute_batch_rename_preview};

use super::blocking::{run_blocking_fs, BlockingFsTier};
use super::security::validate_single_name;
use super::types::{
    FmBatchRenameExecuteReq, FmBatchRenamePreviewReq, FmBatchRenamePreviewRow, FmOpResult,
    FmRenameReq,
};
use crate::engine::SyncCoordinator;
use anyhow::Result;
use std::collections::HashSet;

pub async fn rename_item(coord: &SyncCoordinator, req: &FmRenameReq) -> Result<()> {
    let new_name = validate_single_name(&req.new_name)?;
    if req.medium == "local" {
        return local::rename_local_item(coord, &req.item_id, new_name).await;
    }
    cloud::rename_cloud_item(coord, &req.drive_id, &req.item_id, new_name).await
}

pub async fn preview_batch_rename(
    coord: &SyncCoordinator,
    req: &FmBatchRenamePreviewReq,
) -> Result<Vec<FmBatchRenamePreviewRow>> {
    let parent_ids: HashSet<String> = req.items.iter().map(|it| it.parent_id.clone()).collect();
    let siblings_by_parent = if req.medium == "local" {
        local::collect_local_siblings(coord, &req.items, parent_ids).await?
    } else {
        cloud::collect_cloud_siblings(coord, &req.drive_id, parent_ids).await?
    };
    let items = req.items.clone();
    let rule = req.rule.clone();
    let max_name_bytes = if req.medium == "local" {
        Some(rules::LOCAL_MAX_FILENAME_BYTES)
    } else {
        None
    };
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "批量重命名预览计算",
        move || {
            rules::compute_batch_rename_preview_with_limit(
                &items,
                &rule,
                &siblings_by_parent,
                max_name_bytes,
            )
        },
    )
    .await
}

pub async fn execute_batch_rename(
    coord: &SyncCoordinator,
    req: &FmBatchRenameExecuteReq,
) -> Result<FmOpResult> {
    let out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    let active: Vec<&FmBatchRenamePreviewRow> = req
        .items
        .iter()
        .filter(|r| r.changed && r.conflict.is_none())
        .collect();
    if active.is_empty() {
        return Ok(out);
    }

    if req.medium == "local" {
        return local::execute_local_batch_rename(coord, &req.items, out).await;
    }
    cloud::execute_cloud_batch_rename(coord, &req.drive_id, &active, out).await
}
