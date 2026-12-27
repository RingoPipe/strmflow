#![warn(clippy::too_many_lines)]

mod bridge;
mod bridge_upload;
mod cloud;
mod cloud_copy;
mod local;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

#[cfg(test)]
use cloud_copy::copy_cloud_folder_recursive;

use super::security::validate_single_name;
use super::types::{FmDeleteReq, FmEntry, FmMkdirReq, FmOpResult, FmTransferReq};
use crate::engine::SyncCoordinator;
use anyhow::{bail, Result};
use std::time::Instant;

pub async fn mkdir(coord: &SyncCoordinator, req: &FmMkdirReq) -> Result<FmEntry> {
    let started = Instant::now();
    let name = validate_single_name(&req.name)?;
    let res = if req.medium == "local" {
        local::mkdir_local(coord, &req.parent_path, name).await
    } else {
        cloud::mkdir_cloud(coord, &req.drive_id, &req.parent_id, name).await
    };
    let latency_ms = started.elapsed().as_millis();
    match &res {
        Ok(entry) => {
            tracing::info!(
                medium = %req.medium,
                name = %entry.name,
                latency_ms = %latency_ms,
                "文件管理新建目录成功"
            );
        }
        Err(err) => {
            tracing::warn!(
                medium = %req.medium,
                name = %req.name,
                latency_ms = %latency_ms,
                error = %err,
                "文件管理新建目录失败"
            );
        }
    }
    res
}

pub async fn delete_items(coord: &SyncCoordinator, req: &FmDeleteReq) -> Result<FmOpResult> {
    let started = Instant::now();
    let out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    let res = if req.medium == "local" {
        local::delete_local_items(coord, &req.item_ids, out).await
    } else {
        cloud::delete_cloud_items(coord, &req.drive_id, &req.item_ids, out).await
    };
    let latency_ms = started.elapsed().as_millis();
    match &res {
        Ok(op) if op.failed == 0 => {
            tracing::info!(
                medium = %req.medium,
                requested = req.item_ids.len(),
                succeeded = op.succeeded,
                latency_ms = %latency_ms,
                "文件管理删除完成"
            );
        }
        Ok(op) => {
            tracing::warn!(
                medium = %req.medium,
                requested = req.item_ids.len(),
                succeeded = op.succeeded,
                failed = op.failed,
                latency_ms = %latency_ms,
                "文件管理删除部分失败"
            );
        }
        Err(err) => {
            tracing::warn!(
                medium = %req.medium,
                requested = req.item_ids.len(),
                latency_ms = %latency_ms,
                error = %err,
                "文件管理删除失败"
            );
        }
    }
    res
}

pub async fn transfer_items(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
) -> Result<FmOpResult> {
    let (op, _) = transfer_items_with_migration(coord, req, is_move, None).await?;
    Ok(op)
}

pub async fn transfer_items_with_migration(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
    migration: Option<&crate::engine::media_migrate::FmMoveMigrationOpts>,
) -> Result<(
    FmOpResult,
    Option<crate::engine::media_migrate::FmMoveMigrationSummary>,
)> {
    let started = Instant::now();
    let action = if is_move { "移动" } else { "复制" };
    let out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    let res = match (req.src_medium.as_str(), req.dst_medium.as_str()) {
        ("local", "local") => Ok((
            local::transfer_local_to_local(coord, req, is_move, out).await?,
            None,
        )),
        ("gdrive", "gdrive") => {
            cloud::transfer_cloud_to_cloud_with_migration(coord, req, is_move, migration, out).await
        }
        ("gdrive", "local") => Ok((
            bridge::transfer_cloud_to_local(coord, req, out).await?,
            None,
        )),
        ("local", "gdrive") => Ok((
            bridge::transfer_local_to_cloud(coord, req, is_move, out).await?,
            None,
        )),
        _ => bail!("不支持的跨介质传输组合"),
    };
    let latency_ms = started.elapsed().as_millis();
    match &res {
        Ok((op, mig)) if op.failed == 0 => {
            tracing::info!(
                action,
                src = %req.src_medium,
                dst = %req.dst_medium,
                requested = req.item_ids.len(),
                succeeded = op.succeeded,
                migrated = mig.is_some(),
                latency_ms = %latency_ms,
                "文件管理传输完成"
            );
        }
        Ok((op, mig)) => {
            tracing::warn!(
                action,
                src = %req.src_medium,
                dst = %req.dst_medium,
                requested = req.item_ids.len(),
                succeeded = op.succeeded,
                failed = op.failed,
                migrated = mig.is_some(),
                latency_ms = %latency_ms,
                "文件管理传输部分失败"
            );
        }
        Err(err) => {
            tracing::warn!(
                action,
                src = %req.src_medium,
                dst = %req.dst_medium,
                requested = req.item_ids.len(),
                latency_ms = %latency_ms,
                error = %err,
                "文件管理传输失败"
            );
        }
    }
    res
}
