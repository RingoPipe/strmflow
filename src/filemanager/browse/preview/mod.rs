mod cloud;
mod helpers;
mod local;

#[cfg(test)]
mod tests;

use crate::engine::SyncCoordinator;
use crate::filemanager::types::{FmPreviewQuery, FmPreviewResp, FmSaveContentReq};
use anyhow::Result;
use axum::body::Body;

pub async fn preview_file(coord: &SyncCoordinator, q: &FmPreviewQuery) -> Result<FmPreviewResp> {
    if q.medium == "local" {
        return local::preview_local_file(coord, &q.item_id).await;
    }
    cloud::preview_cloud_file(coord, &q.drive_id, &q.item_id).await
}

pub async fn save_file_content(coord: &SyncCoordinator, req: &FmSaveContentReq) -> Result<()> {
    if req.medium == "local" {
        return local::save_local_file_content(coord, &req.item_id, &req.content).await;
    }
    cloud::save_cloud_file_content(coord, &req.drive_id, &req.item_id, &req.content).await
}

pub async fn open_raw_stream(
    coord: &SyncCoordinator,
    q: &FmPreviewQuery,
) -> Result<(Body, String)> {
    if q.medium == "local" {
        return local::open_local_raw_stream(coord, &q.item_id).await;
    }
    cloud::open_cloud_raw_stream(coord, &q.drive_id, &q.item_id).await
}
