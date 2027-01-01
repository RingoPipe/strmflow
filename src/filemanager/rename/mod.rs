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
use std::time::Instant;

pub async fn rename_item(coord: &SyncCoordinator, req: &FmRenameReq) -> Result<()> {
    let started = Instant::now();
    let new_name = validate_single_name(&req.new_name)?;
    let res = if req.medium == "local" {
        local::rename_local_item(coord, &req.item_id, new_name).await
    } else {
        cloud::rename_cloud_item(coord, &req.drive_id, &req.item_id, new_name).await
    };
    let latency_ms = started.elapsed().as_millis();
    match &res {
        Ok(()) => {
            tracing::info!(
                medium = %req.medium,
                new_name = %req.new_name,
                latency_ms = %latency_ms,
                "文件管理重命名成功"
            );
        }
        Err(err) => {
            tracing::warn!(
                medium = %req.medium,
                new_name = %req.new_name,
                latency_ms = %latency_ms,
                error = %err,
                "文件管理重命名失败"
            );
        }
    }
    res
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
    let started = Instant::now();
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
        tracing::debug!(
            medium = %req.medium,
            total = req.items.len(),
            "批量重命名无有效变更项，直接跳过"
        );
        return Ok(out);
    }

    let active_count = active.len();
    let res = if req.medium == "local" {
        local::execute_local_batch_rename(coord, &req.items, out).await
    } else {
        cloud::execute_cloud_batch_rename(coord, &req.drive_id, &active, out).await
    };
    let latency_ms = started.elapsed().as_millis();
    match &res {
        Ok(op) if op.failed == 0 => {
            tracing::info!(
                medium = %req.medium,
                active = active_count,
                succeeded = op.succeeded,
                latency_ms = %latency_ms,
                "批量重命名完成"
            );
        }
        Ok(op) => {
            tracing::warn!(
                medium = %req.medium,
                active = active_count,
                succeeded = op.succeeded,
                failed = op.failed,
                latency_ms = %latency_ms,
                "批量重命名部分失败"
            );
        }
        Err(err) => {
            tracing::warn!(
                medium = %req.medium,
                active = active_count,
                latency_ms = %latency_ms,
                error = %err,
                "批量重命名失败"
            );
        }
    }
    res
}
