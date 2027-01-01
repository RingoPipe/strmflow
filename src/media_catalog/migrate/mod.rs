mod context;
mod metadata;
mod transfer;
mod version;

#[cfg(test)]
pub(super) use context::join_confined_child;
#[cfg(test)]
pub(super) use metadata::{
    copy_season_shared_metadata_non_destructive, copy_show_root_metadata_non_destructive,
};
#[cfg(test)]
pub(super) use transfer::apply_transfer_result;

use super::types::{
    MediaCatalogMigrateItemReq, MediaCatalogMigrateReq, MediaCatalogMigrateResp, MergeVersionsReq,
};
use super::version_merge::merge_version_filenames;
use crate::engine::SyncCoordinator;
use crate::models::MediaMigrationGranularity;
use anyhow::Result;
use context::prepare_migration_context;
use std::time::Instant;
use transfer::{migrate_season_item, migrate_series_item};
use version::migrate_version_item;

async fn maybe_premerge_cluster_before_move(
    coord: &SyncCoordinator,
    src_task_id: &str,
    item: &MediaCatalogMigrateItemReq,
    show_id: &str,
    show_name: &str,
    out: &mut MediaCatalogMigrateResp,
) {
    let target = item.merge_target_group.trim();
    if target.is_empty() || item.merge_source_groups.is_empty() || item.file_ids.is_empty() {
        return;
    }
    if let Err(err) = merge_version_filenames(
        coord,
        &MergeVersionsReq {
            task_id: src_task_id.to_string(),
            folder_id: show_id.to_string(),
            season_number: item.season_number,
            file_ids: item.file_ids.clone(),
            source_release_groups: item.merge_source_groups.clone(),
            target_release_group: target.to_string(),
            refresh_emby: false,
        },
    )
    .await
    {
        out.errors.push(format!(
            "迁移前规范合并 '{}' 版本命名失败: {}",
            show_name, err
        ));
    }
}

pub async fn execute_catalog_migration(
    coord: &SyncCoordinator,
    req: &MediaCatalogMigrateReq,
) -> Result<MediaCatalogMigrateResp> {
    if req.items.is_empty() {
        return Ok(MediaCatalogMigrateResp::default());
    }
    let started = Instant::now();
    let ctx = prepare_migration_context(coord, req).await?;
    tracing::info!(
        src_task = %ctx.req.src_task_id,
        dst_task = %ctx.req.dst_task_id,
        src_drive = %ctx.src_drive.drive_name,
        dst_drive = %ctx.dst_drive.drive_name,
        items = req.items.len(),
        "开始执行媒体无损迁移"
    );

    let mut out = MediaCatalogMigrateResp::default();
    for item in &req.items {
        if coord.is_shutting_down() {
            out.errors
                .push("服务正在关闭，已中止剩余迁移项".to_string());
            break;
        }
        let fid = item.folder_id.trim();
        if fid.is_empty() {
            continue;
        }
        let show_node_opt = {
            let id_owned = fid.to_string();
            coord
                .db
                .run_blocking(move |db| db.get_node(&id_owned))
                .await?
        };
        let Some(show_node) = show_node_opt else {
            out.errors.push(format!("源目录节点不存在: {}", fid));
            continue;
        };
        if show_node.drive_id != ctx.src_drive.drive_id || !show_node.is_dir || show_node.trashed {
            out.errors
                .push(format!("源目录节点不属于当前源任务或不可用: {}", fid));
            continue;
        }

        match item.granularity {
            MediaMigrationGranularity::Series => {
                maybe_premerge_cluster_before_move(
                    coord,
                    &ctx.req.src_task_id,
                    item,
                    &show_node.id,
                    &show_node.name,
                    &mut out,
                )
                .await;
                migrate_series_item(&ctx, &show_node, &mut out).await;
            }
            MediaMigrationGranularity::Season => {
                maybe_premerge_cluster_before_move(
                    coord,
                    &ctx.req.src_task_id,
                    item,
                    &show_node.id,
                    &show_node.name,
                    &mut out,
                )
                .await;
                migrate_season_item(&ctx, item, &show_node, &mut out).await;
            }
            MediaMigrationGranularity::Version => {
                migrate_version_item(&ctx, item, &show_node, &mut out).await;
            }
        }
    }

    if out.errors.is_empty() {
        tracing::info!(
            src_task = %ctx.req.src_task_id,
            dst_task = %ctx.req.dst_task_id,
            migrated = out.migrated_items,
            moved_meta = out.moved_meta_files,
            rebuilt_strms = out.regenerated_strms,
            skipped = out.skipped_conflicts,
            latency_ms = started.elapsed().as_millis() as u64,
            "媒体无损迁移完成"
        );
    } else {
        tracing::warn!(
            src_task = %ctx.req.src_task_id,
            dst_task = %ctx.req.dst_task_id,
            migrated = out.migrated_items,
            errors = out.errors.len(),
            first_error = %out.errors[0],
            latency_ms = started.elapsed().as_millis() as u64,
            "媒体无损迁移完成但存在告警"
        );
    }

    Ok(out)
}
