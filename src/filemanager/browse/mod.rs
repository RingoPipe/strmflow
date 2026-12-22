mod cloud;
mod local;
mod preview;

#[cfg(test)]
mod tests;

#[cfg(test)]
use cloud::describe_drive_carrier;
#[cfg(test)]
pub(super) use local::build_local_breadcrumbs;
pub use preview::{open_raw_stream, preview_file, save_file_content};

use super::security::resolve_allowed_existing_path;
use super::types::{FmListQuery, FmListResp, FmSearchQuery, FmSearchResp, FmStorageMedium};
use crate::engine::SyncCoordinator;
use anyhow::Result;

pub async fn list_storage_media(coord: &SyncCoordinator) -> Result<Vec<FmStorageMedium>> {
    let cfg = coord.db.load_config()?;
    let (drives, accounts, tasks) = coord
        .db
        .run_blocking(move |db| {
            let drives = db.list_drives()?;
            let accounts = db.list_accounts()?;
            let tasks = db.list_tasks()?;
            Ok((drives, accounts, tasks))
        })
        .await?;

    let mut media = local::collect_local_storage_media(coord, cfg, tasks).await?;
    cloud::append_cloud_storage_media(coord, drives, &accounts, &mut media).await;
    Ok(media)
}

pub async fn list_directory(coord: &SyncCoordinator, q: &FmListQuery) -> Result<FmListResp> {
    if q.medium == "local" {
        return local::list_local_directory(coord, q).await;
    }
    cloud::list_cloud_directory(coord, q).await
}

pub async fn search_files(coord: &SyncCoordinator, q: &FmSearchQuery) -> Result<FmSearchResp> {
    let kw = q.q.trim();
    if kw.is_empty() {
        if q.medium == "local" && !q.root_path.trim().is_empty() {
            let _ = resolve_allowed_existing_path(coord, q.root_path.trim()).await?;
        }
        return Ok(FmSearchResp {
            medium: q.medium.clone(),
            query: String::new(),
            truncated: false,
            entries: Vec::new(),
        });
    }
    let limit = q.limit.clamp(1, 300);

    if q.medium == "local" {
        return local::search_local_files(coord, q, kw, limit).await;
    }
    cloud::search_cloud_files(coord, q, kw, limit).await
}
