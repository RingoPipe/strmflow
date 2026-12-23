#![warn(clippy::too_many_lines)]

mod grouping;
mod migrate;
mod parser;
mod poster;
mod rules;
mod scanner;
mod types;
mod version_merge;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub use migrate::execute_catalog_migration;
pub use poster::resolve_catalog_poster_bytes;
pub use rules::{
    approve_media_migration_batch, execute_pending_media_migration_items, run_media_migration_rule,
    spawn_approve_media_migration_batch,
};
pub use types::{
    EpisodeCellState, MediaCatalogCard, MediaCatalogEntryDetail, MediaCatalogListResp,
    MediaCatalogMigrateItemReq, MediaCatalogMigrateReq, MediaCatalogMigrateResp,
    MediaSeriesOverrideReq, MergeVersionsReq, MergeVersionsResp, MergeableVersionCluster,
    RuleEvalReport, RuleMatchCandidate, SeasonBriefSummary, SeasonCatalogDetail,
    VersionEpisodeCell, VersionProgressRow,
};
pub use version_merge::merge_version_filenames;

use crate::engine::SyncCoordinator;
use crate::models::{resolve_effective_tmdb_api_key, MediaSeriesOverrideRecord};
use anyhow::{anyhow, Result};
use chrono::Utc;
use grouping::enrich_scanned_entry;
use scanner::scan_task_media_entries;

pub async fn list_task_media_catalog(
    coord: &SyncCoordinator,
    task_id: &str,
    force_refresh: bool,
) -> Result<MediaCatalogListResp> {
    let cfg = coord.db.load_config()?;
    let task = coord
        .db
        .get_task(task_id)
        .await?
        .ok_or_else(|| anyhow!("同步任务不存在: {}", task_id))?;
    let drive = coord
        .db
        .get_drive(&task.drive_id)
        .await?
        .ok_or_else(|| anyhow!("任务关联的网盘不存在: {}", task.drive_id))?;

    let scanned = scan_task_media_entries(coord, &cfg, &drive, &task, None).await?;
    let overrides = coord
        .db
        .list_media_series_overrides()
        .await
        .unwrap_or_default();

    let mut items = Vec::with_capacity(scanned.len());
    for entry in &scanned {
        let ov = overrides.get(&entry.series_key);
        let detail = enrich_scanned_entry(coord, &cfg, entry, ov, false, force_refresh).await;
        items.push(detail.card);
    }

    let global_key = !cfg.strm_defaults.tmdb_api_key.trim().is_empty();
    let effective_key = !resolve_effective_tmdb_api_key(&cfg).is_empty();
    let tmdb_source = if global_key {
        "global".to_string()
    } else if effective_key {
        "telegram_fallback".to_string()
    } else {
        "none".to_string()
    };

    Ok(MediaCatalogListResp {
        task_id: task.id,
        task_name: task.name,
        drive_id: drive.drive_id,
        has_tmdb_key: effective_key,
        tmdb_source,
        bangumi_enabled: cfg.strm_defaults.enable_bangumi_fallback,
        items,
    })
}

pub async fn get_media_catalog_entry_detail(
    coord: &SyncCoordinator,
    task_id: &str,
    folder_id: &str,
    force_refresh: bool,
) -> Result<MediaCatalogEntryDetail> {
    let cfg = coord.db.load_config()?;
    let task = coord
        .db
        .get_task(task_id)
        .await?
        .ok_or_else(|| anyhow!("同步任务不存在: {}", task_id))?;
    let drive = coord
        .db
        .get_drive(&task.drive_id)
        .await?
        .ok_or_else(|| anyhow!("任务关联的网盘不存在: {}", task.drive_id))?;

    let scanned = scan_task_media_entries(coord, &cfg, &drive, &task, Some(folder_id)).await?;
    let entry = scanned
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("媒体目录条目不存在: {}", folder_id))?;
    let ov = coord
        .db
        .get_media_series_override(&entry.series_key)
        .await
        .ok()
        .flatten();
    Ok(enrich_scanned_entry(coord, &cfg, &entry, ov.as_ref(), true, force_refresh).await)
}

pub async fn save_media_series_override(
    coord: &SyncCoordinator,
    req: &MediaSeriesOverrideReq,
) -> Result<MediaCatalogEntryDetail> {
    let task = coord
        .db
        .get_task(&req.task_id)
        .await?
        .ok_or_else(|| anyhow!("同步任务不存在: {}", req.task_id))?;
    let series_key = format!("{}:{}", task.drive_id, req.folder_id.trim());
    let mode = match req.grouping_mode.trim() {
        "tmdb_default" => "tmdb_default",
        "tmdb_episode_group" => "tmdb_episode_group",
        "bangumi" => "bangumi",
        _ => "auto",
    };
    coord
        .db
        .upsert_media_series_override(MediaSeriesOverrideRecord {
            series_key,
            tmdb_id: req.tmdb_id.filter(|&id| id > 0),
            bangumi_id: req.bangumi_id.filter(|&id| id > 0),
            grouping_mode: mode.to_string(),
            episode_group_id: req.episode_group_id.trim().to_string(),
            episode_group_name: req.episode_group_name.trim().to_string(),
            updated_at: Utc::now().timestamp(),
        })
        .await?;
    get_media_catalog_entry_detail(coord, &req.task_id, &req.folder_id, false).await
}
