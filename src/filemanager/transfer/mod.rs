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

pub async fn mkdir(coord: &SyncCoordinator, req: &FmMkdirReq) -> Result<FmEntry> {
    let name = validate_single_name(&req.name)?;
    if req.medium == "local" {
        return local::mkdir_local(coord, &req.parent_path, name).await;
    }
    cloud::mkdir_cloud(coord, &req.drive_id, &req.parent_id, name).await
}

pub async fn delete_items(coord: &SyncCoordinator, req: &FmDeleteReq) -> Result<FmOpResult> {
    let out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    if req.medium == "local" {
        return local::delete_local_items(coord, &req.item_ids, out).await;
    }
    cloud::delete_cloud_items(coord, &req.drive_id, &req.item_ids, out).await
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
    let out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    match (req.src_medium.as_str(), req.dst_medium.as_str()) {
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
    }
}
