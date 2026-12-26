use super::classify::task_video_exts;
use super::entry_builder::{build_scanned_media_entry, EntryScanContext};
use super::subtree::{load_raw_entries, resolve_task_root_cloud_and_local};
use super::types::ScannedMediaEntry;
use crate::engine::SyncCoordinator;
use crate::models::{AppConfig, DriveRecord, SyncTask};
use anyhow::Result;

pub(in crate::media_catalog) async fn scan_task_media_entries(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    drive: &DriveRecord,
    task: &SyncTask,
    only_folder_id: Option<&str>,
) -> Result<Vec<ScannedMediaEntry>> {
    let Some((root_cloud_path, local_strm_root)) = resolve_task_root_cloud_and_local(drive, task)
    else {
        return Ok(Vec::new());
    };

    let raw_entries = load_raw_entries(coord, drive, &root_cloud_path, only_folder_id).await?;
    let ctx = EntryScanContext {
        task_id: task.id.clone(),
        drive_id: drive.drive_id.clone(),
        root_cloud_path,
        local_strm_root,
        video_exts: task_video_exts(task),
        cfg: cfg.clone(),
    };

    tokio::task::spawn_blocking(move || {
        let mut results: Vec<ScannedMediaEntry> = raw_entries
            .into_iter()
            .filter_map(|raw| build_scanned_media_entry(&ctx, raw))
            .collect();
        results.sort_by(|a, b| {
            b.latest_modified_at
                .cmp(&a.latest_modified_at)
                .then_with(|| a.title.cmp(&b.title))
        });
        results
    })
    .await
    .map_err(Into::into)
}
