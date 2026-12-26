use super::super::migrate::execute_catalog_migration;
use super::super::types::{
    MediaCatalogMigrateItemReq, MediaCatalogMigrateReq, MediaCatalogMigrateResp,
};
use crate::engine::SyncCoordinator;
use crate::models::{PendingApprovalBatch, PendingMediaMigrationItem, SharedMetaSyncMode};
use anyhow::{anyhow, Result};
use std::collections::HashMap;

type PendingMigrationGroupKey = (
    String,
    String,
    String,
    String,
    SharedMetaSyncMode,
    bool,
    bool,
);

pub async fn execute_pending_media_migration_items(
    coord: &SyncCoordinator,
    items: &[PendingMediaMigrationItem],
) -> Result<MediaCatalogMigrateResp> {
    let mut grouped: HashMap<PendingMigrationGroupKey, Vec<MediaCatalogMigrateItemReq>> =
        HashMap::new();
    for it in items {
        let key = (
            it.src_task_id.clone(),
            it.dst_task_id.clone(),
            it.dst_subpath.clone(),
            it.conflict_policy.clone(),
            it.shared_meta_mode,
            it.refresh_emby,
            it.refresh_rclone,
        );
        grouped
            .entry(key)
            .or_default()
            .push(MediaCatalogMigrateItemReq {
                folder_id: it.folder_id.clone(),
                granularity: it.granularity,
                season_number: it.season_number,
                season_folder_id: it.season_folder_id.clone(),
                season_folder_name: it.season_folder_name.clone(),
                version_key: it.version_key.clone(),
                file_ids: it.file_ids.clone(),
                merge_target_group: it.merge_target_group.clone(),
                merge_source_groups: it.merge_source_groups.clone(),
            });
    }
    let mut total = MediaCatalogMigrateResp::default();
    for (
        (
            src_task_id,
            dst_task_id,
            dst_subpath,
            conflict_policy,
            shared_meta_mode,
            refresh_emby,
            refresh_rclone,
        ),
        batch_items,
    ) in grouped
    {
        let res = execute_catalog_migration(
            coord,
            &MediaCatalogMigrateReq {
                src_task_id,
                dst_task_id,
                dst_subpath,
                conflict_policy,
                shared_meta_mode,
                refresh_emby,
                refresh_rclone,
                items: batch_items,
            },
        )
        .await?;
        total.migrated_items += res.migrated_items;
        total.moved_meta_files += res.moved_meta_files;
        total.regenerated_strms += res.regenerated_strms;
        total.skipped_conflicts += res.skipped_conflicts;
        total.errors.extend(res.errors);
    }
    Ok(total)
}

async fn execute_media_migration_approval_batch_with_job(
    coord: &SyncCoordinator,
    batch: PendingApprovalBatch,
    selected_keys: Option<Vec<String>>,
    merge_target_overrides: Option<HashMap<String, String>>,
    t0: std::time::Instant,
    job_guard: crate::engine::ActiveJobGuard,
) -> Result<crate::models::SyncExecutionStats> {
    let selected_set: Option<std::collections::HashSet<String>> = selected_keys
        .filter(|keys| !keys.is_empty())
        .map(|keys| keys.into_iter().collect());
    let mut chosen: Vec<_> = batch
        .media_migration_items
        .iter()
        .filter(|it| {
            selected_set
                .as_ref()
                .map(|set| set.contains(&it.item_key))
                .unwrap_or(true)
        })
        .cloned()
        .collect();
    if let Some(overrides) = merge_target_overrides.as_ref() {
        for item in &mut chosen {
            if let Some(target) = overrides.get(&item.item_key) {
                item.merge_target_group = target.trim().to_string();
            }
        }
    }
    if chosen.is_empty() {
        let _ = coord.db.take_pending_approval(&batch.id).await?;
        drop(job_guard);
        return Ok(crate::models::SyncExecutionStats {
            task_id: batch.task_id,
            task_name: batch.task_name,
            duration_ms: t0.elapsed().as_millis(),
            ..Default::default()
        });
    }
    let res = execute_pending_media_migration_items(coord, &chosen).await?;
    let mut stats = crate::models::SyncExecutionStats {
        task_id: batch.task_id.clone(),
        task_name: batch.task_name.clone(),
        strm_created: res.regenerated_strms,
        meta_downloaded: res.moved_meta_files,
        duration_ms: t0.elapsed().as_millis(),
        errors: res.errors.clone(),
        ..Default::default()
    };
    if res.errors.is_empty() {
        let _ = coord.db.take_pending_approval(&batch.id).await?;
    } else {
        stats.errors.push(format!(
            "批次 '{}' 存在 {} 条迁移错误，已保留审批记录供复查",
            batch.task_name,
            res.errors.len()
        ));
    }
    coord.emit_log(
        if res.errors.is_empty() {
            "SUCCESS"
        } else {
            "WARN"
        },
        "MediaMigrate",
        format!(
            "已执行归档审批「{}」：迁移 {} 项、无损搬移 {} 个元数据、重建 {} 个 STRM（错误 {}）",
            batch.task_name,
            res.migrated_items,
            res.moved_meta_files,
            res.regenerated_strms,
            res.errors.len()
        ),
    );
    drop(job_guard);
    Ok(stats)
}

pub async fn approve_media_migration_batch(
    coord: &SyncCoordinator,
    batch_id: &str,
    selected_keys: Option<Vec<String>>,
    merge_target_overrides: Option<HashMap<String, String>>,
) -> Result<crate::models::SyncExecutionStats> {
    let _claim_guard = coord
        .try_claim_pending_approval(batch_id)
        .ok_or_else(|| anyhow!("待审批批次 '{}' 正在执行中", batch_id))?;
    let t0 = std::time::Instant::now();
    let batch = coord
        .db
        .get_pending_approval(batch_id)
        .await?
        .ok_or_else(|| anyhow!("待审批批次 '{}' 不存在", batch_id))?;
    let job_guard = coord.begin_job(
        "approval_execute",
        &batch.task_id,
        &batch.task_name,
        "放行媒体归档迁移",
        "正在无损迁移网盘文件与本地元数据...",
    );
    execute_media_migration_approval_batch_with_job(
        coord,
        batch,
        selected_keys,
        merge_target_overrides,
        t0,
        job_guard,
    )
    .await
}

pub async fn spawn_approve_media_migration_batch(
    coord: &SyncCoordinator,
    batch_id: &str,
    selected_keys: Option<Vec<String>>,
    merge_target_overrides: Option<HashMap<String, String>>,
) -> Result<crate::models::TaskRunStartResponse> {
    if coord.is_shutting_down() {
        anyhow::bail!("服务正在关闭，无法启动审批任务");
    }
    let claim_guard = coord
        .try_claim_pending_approval(batch_id)
        .ok_or_else(|| crate::engine::ApprovalBatchInFlightError::new(batch_id))?;
    let batch = coord
        .db
        .get_pending_approval(batch_id)
        .await?
        .ok_or_else(|| crate::engine::ApprovalBatchNotFoundError::new(batch_id))?;
    let job_guard = coord.begin_job(
        "approval_execute",
        &batch.task_id,
        &batch.task_name,
        "放行媒体归档迁移",
        "正在无损迁移网盘文件与本地元数据...",
    );
    let job_id = job_guard.id().to_string();
    let task_name = batch.task_name.clone();
    let coord_bg = coord.clone();
    let t0 = std::time::Instant::now();
    let spawned = coord.spawn_background_task(async move {
        let _claim_guard = claim_guard;
        let batch_task_name = batch.task_name.clone();
        if let Err(err) = execute_media_migration_approval_batch_with_job(
            &coord_bg,
            batch,
            selected_keys,
            merge_target_overrides,
            t0,
            job_guard,
        )
        .await
        {
            coord_bg.emit_log(
                "ERROR",
                "MediaMigrate",
                format!("后台执行归档审批 '{}' 失败: {}", batch_task_name, err),
            );
        }
    });
    if !spawned {
        anyhow::bail!("服务正在关闭，无法启动审批任务");
    }
    Ok(crate::models::TaskRunStartResponse {
        started: true,
        job_id,
        message: format!(
            "已启动「{}」后台放行媒体归档迁移，可在顶部进度条查看实时进度",
            task_name
        ),
    })
}
