#![warn(clippy::too_many_lines)]

mod grouping;
mod migrate;
mod parser;
mod poster;
mod poster_thumb;
mod rules;
mod scanner;
mod types;
mod version_merge;

#[cfg(test)]
mod tests;

pub use migrate::execute_catalog_migration;
pub use poster::{resolve_catalog_poster_bytes, CatalogPosterLookup};
pub use poster_thumb::normalize_poster_target_width;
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
use futures::stream::{self, StreamExt};
use grouping::{build_card_from_cached_meta, enrich_scanned_entry, today_ymd};
use parking_lot::Mutex;
use scanner::{scan_task_media_entries, ScannedMediaEntry};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Instant;

const BG_ENRICH_CONCURRENCY: usize = 6;

static IN_FLIGHT_ENRICH_TASKS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

struct TaskEnrichGuard {
    task_id: String,
}

impl Drop for TaskEnrichGuard {
    fn drop(&mut self) {
        IN_FLIGHT_ENRICH_TASKS.lock().remove(&self.task_id);
    }
}

fn spawn_background_catalog_enrichment(
    coord: SyncCoordinator,
    cfg: crate::models::AppConfig,
    task_id: String,
    entries: Vec<ScannedMediaEntry>,
    overrides: HashMap<String, MediaSeriesOverrideRecord>,
    force_refresh: bool,
) -> bool {
    if entries.is_empty() || coord.is_shutting_down() {
        return IN_FLIGHT_ENRICH_TASKS.lock().contains(&task_id);
    }
    {
        let mut guard = IN_FLIGHT_ENRICH_TASKS.lock();
        if !guard.insert(task_id.clone()) {
            return true;
        }
    }
    let release = TaskEnrichGuard {
        task_id: task_id.clone(),
    };
    let entry_count = entries.len();
    let coord_for_spawn = coord.clone();
    tracing::info!(
        task_id = %task_id,
        pending_count = entry_count,
        force_refresh = force_refresh,
        "启动媒体目录后台官方数据补全"
    );
    coord_for_spawn.spawn_background_task(async move {
        let _release = release;
        let started = Instant::now();
        let coord_ref = &coord;
        let cfg_ref = &cfg;
        let overrides_ref = &overrides;
        stream::iter(entries)
            .for_each_concurrent(BG_ENRICH_CONCURRENCY, |entry| async move {
                if coord_ref.is_shutting_down() {
                    return;
                }
                let ov = overrides_ref.get(&entry.series_key);
                let _ = enrich_scanned_entry(coord_ref, cfg_ref, &entry, ov, false, force_refresh)
                    .await;
            })
            .await;
        tracing::info!(
            task_id = %task_id,
            processed = entry_count,
            latency_ms = started.elapsed().as_millis() as u64,
            "媒体目录后台官方数据补全完成"
        );
    })
}

pub async fn list_task_media_catalog(
    coord: &SyncCoordinator,
    task_id: &str,
    force_refresh: bool,
) -> Result<MediaCatalogListResp> {
    let started = Instant::now();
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
    let cache_map = coord
        .db
        .list_fresh_media_meta_cache(Utc::now().timestamp())
        .await
        .unwrap_or_default();

    let global_key = !cfg.strm_defaults.tmdb_api_key.trim().is_empty();
    let effective_key = !resolve_effective_tmdb_api_key(&cfg).is_empty();
    let bangumi_enabled = cfg.strm_defaults.enable_bangumi_fallback;
    let today = today_ymd();

    let mut items = Vec::with_capacity(scanned.len());
    let mut to_enrich = Vec::new();
    for entry in &scanned {
        let ov = overrides.get(&entry.series_key);
        let (card, needs_remote) = build_card_from_cached_meta(
            entry,
            ov,
            &cache_map,
            effective_key,
            bangumi_enabled,
            &today,
        );
        items.push(card);
        if (force_refresh && (effective_key || bangumi_enabled)) || needs_remote {
            to_enrich.push(entry.clone());
        }
    }

    let pending_enrich_count = to_enrich.len();
    let enriching = spawn_background_catalog_enrichment(
        coord.clone(),
        cfg.clone(),
        task.id.clone(),
        to_enrich,
        overrides,
        force_refresh,
    );

    let tmdb_source = if global_key {
        "global".to_string()
    } else if effective_key {
        "telegram_fallback".to_string()
    } else {
        "none".to_string()
    };

    tracing::debug!(
        task_id = %task.id,
        task_name = %task.name,
        items = items.len(),
        pending_enrich = pending_enrich_count,
        enriching = enriching,
        force_refresh = force_refresh,
        has_tmdb_key = effective_key,
        bangumi_enabled = bangumi_enabled,
        latency_ms = started.elapsed().as_millis() as u64,
        "完成媒体目录扫描"
    );

    Ok(MediaCatalogListResp {
        task_id: task.id,
        task_name: task.name,
        drive_id: drive.drive_id,
        has_tmdb_key: effective_key,
        tmdb_source,
        bangumi_enabled,
        enriching,
        pending_enrich_count,
        items,
    })
}

pub async fn get_media_catalog_entry_detail(
    coord: &SyncCoordinator,
    task_id: &str,
    folder_id: &str,
    force_refresh: bool,
) -> Result<MediaCatalogEntryDetail> {
    let started = Instant::now();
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
    let detail = enrich_scanned_entry(coord, &cfg, &entry, ov.as_ref(), true, force_refresh).await;
    tracing::debug!(
        task_id = %task.id,
        title = %detail.card.title,
        grouping = %detail.card.grouping_label,
        seasons = detail.seasons.len(),
        force_refresh = force_refresh,
        latency_ms = started.elapsed().as_millis() as u64,
        "加载媒体条目详情完成"
    );
    Ok(detail)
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
    tracing::info!(
        task_id = %req.task_id,
        folder_id = %req.folder_id.trim(),
        grouping_mode = mode,
        episode_group_id = %req.episode_group_id.trim(),
        "保存媒体编集基准覆盖"
    );
    get_media_catalog_entry_detail(coord, &req.task_id, &req.folder_id, false).await
}
