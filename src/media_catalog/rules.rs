use super::grouping::enrich_scanned_entry;
use super::migrate::execute_catalog_migration;
use super::scanner::scan_task_media_entries;
use super::types::{
    MediaCatalogEntryDetail, MediaCatalogMigrateItemReq, MediaCatalogMigrateReq,
    MediaCatalogMigrateResp, RuleEvalReport, RuleMatchCandidate, SeasonCatalogDetail,
};
use crate::engine::SyncCoordinator;
use crate::models::{
    ApprovalBatchKind, MediaMigrationCompletionScope, MediaMigrationExecutionMode,
    MediaMigrationGranularity, MediaMigrationRule, MediaMigrationVersionPolicy,
    PendingApprovalBatch, PendingMediaMigrationItem, SharedMetaSyncMode,
};
use anyhow::{anyhow, Result};
use chrono::Utc;
use futures::stream::{self, StreamExt};
use std::collections::HashMap;
use uuid::Uuid;

const RULE_EVAL_CONCURRENCY: usize = 6;

fn season_matches_version_policy(
    season: &SeasonCatalogDetail,
    rule: &MediaMigrationRule,
    now_ts: i64,
) -> bool {
    if season.versions.is_empty() {
        return false;
    }
    match rule.version_policy {
        MediaMigrationVersionPolicy::AllVersions => season.versions.iter().all(|v| v.complete),
        MediaMigrationVersionPolicy::PreferredGroups => {
            if rule.preferred_groups.is_empty() {
                return season.versions.iter().any(|v| v.complete);
            }
            season.versions.iter().any(|v| {
                v.complete
                    && rule.preferred_groups.iter().any(|g| {
                        let gl = g.trim().to_ascii_lowercase();
                        !gl.is_empty()
                            && (v.release_group.to_ascii_lowercase().contains(&gl)
                                || v.version_key.to_ascii_lowercase().contains(&gl))
                    })
            })
        }
        MediaMigrationVersionPolicy::AnyVersionQuietDays => {
            let quiet_secs = i64::from(rule.quiet_days) * 86_400;
            let latest_mod = season
                .versions
                .iter()
                .map(|v| v.latest_modified_at)
                .max()
                .unwrap_or(0);
            let is_quiet = latest_mod == 0 || now_ts.saturating_sub(latest_mod) >= quiet_secs;
            is_quiet && season.versions.iter().any(|v| v.complete)
        }
    }
}

pub(super) fn evaluate_entry_against_rule(
    detail: &MediaCatalogEntryDetail,
    rule: &MediaMigrationRule,
    now_ts: i64,
) -> Vec<RuleMatchCandidate> {
    let mut out = Vec::new();
    let non_special: Vec<&SeasonCatalogDetail> = detail
        .seasons
        .iter()
        .filter(|s| s.season_number > 0)
        .collect();
    if non_special.is_empty() {
        return out;
    }

    match rule.granularity {
        MediaMigrationGranularity::Series => {
            let completion_ok = match rule.completion_scope {
                MediaMigrationCompletionScope::SeriesEnded => detail.card.series_ended,
                MediaMigrationCompletionScope::SeasonEnded => {
                    non_special.iter().all(|s| s.season_ended)
                }
            };
            if !completion_ok {
                return out;
            }
            let version_ok = non_special
                .iter()
                .all(|s| season_matches_version_policy(s, rule, now_ts));
            if version_ok {
                out.push(RuleMatchCandidate {
                    item_key: format!("series:{}", detail.card.folder_id),
                    folder_id: detail.card.folder_id.clone(),
                    title: detail.card.title.clone(),
                    granularity: MediaMigrationGranularity::Series,
                    season_number: None,
                    season_folder_id: String::new(),
                    season_folder_name: String::new(),
                    version_key: String::new(),
                    file_ids: Vec::new(),
                    summary: format!(
                        "整部完结（{} 季 / {} 集）",
                        non_special.len(),
                        detail.card.present_episodes
                    ),
                });
            }
        }
        MediaMigrationGranularity::Season => {
            for s in non_special {
                if s.folder_id.is_empty() {
                    continue;
                }
                let completion_ok = match rule.completion_scope {
                    MediaMigrationCompletionScope::SeriesEnded => {
                        detail.card.series_ended && s.season_ended
                    }
                    MediaMigrationCompletionScope::SeasonEnded => s.season_ended,
                };
                if completion_ok && season_matches_version_policy(s, rule, now_ts) {
                    out.push(RuleMatchCandidate {
                        item_key: format!("season:{}:{}", detail.card.folder_id, s.season_number),
                        folder_id: detail.card.folder_id.clone(),
                        title: format!("{} · {}", detail.card.title, s.season_name),
                        granularity: MediaMigrationGranularity::Season,
                        season_number: Some(s.season_number),
                        season_folder_id: s.folder_id.clone(),
                        season_folder_name: s.folder_name.clone(),
                        version_key: String::new(),
                        file_ids: Vec::new(),
                        summary: format!(
                            "{} 完结（{}/{} 集，{} 个版本）",
                            s.season_name,
                            s.versions
                                .iter()
                                .map(|v| v.present_count)
                                .max()
                                .unwrap_or(0),
                            s.expected_episodes,
                            s.versions.len()
                        ),
                    });
                }
            }
        }
        MediaMigrationGranularity::Version => {
            for s in non_special {
                let completion_ok = match rule.completion_scope {
                    MediaMigrationCompletionScope::SeriesEnded => {
                        detail.card.series_ended && s.season_ended
                    }
                    MediaMigrationCompletionScope::SeasonEnded => s.season_ended,
                };
                if !completion_ok {
                    continue;
                }
                for v in &s.versions {
                    if !v.complete || v.file_ids.is_empty() {
                        continue;
                    }
                    let version_ok = match rule.version_policy {
                        MediaMigrationVersionPolicy::AllVersions => true,
                        MediaMigrationVersionPolicy::PreferredGroups => {
                            rule.preferred_groups.is_empty()
                                || rule.preferred_groups.iter().any(|g| {
                                    let gl = g.trim().to_ascii_lowercase();
                                    !gl.is_empty()
                                        && (v.release_group.to_ascii_lowercase().contains(&gl)
                                            || v.version_key.to_ascii_lowercase().contains(&gl))
                                })
                        }
                        MediaMigrationVersionPolicy::AnyVersionQuietDays => {
                            let quiet_secs = i64::from(rule.quiet_days) * 86_400;
                            v.latest_modified_at == 0
                                || now_ts.saturating_sub(v.latest_modified_at) >= quiet_secs
                        }
                    };
                    if version_ok {
                        out.push(RuleMatchCandidate {
                            item_key: format!(
                                "version:{}:{}:{}",
                                detail.card.folder_id, s.season_number, v.version_key
                            ),
                            folder_id: detail.card.folder_id.clone(),
                            title: format!(
                                "{} · {} · {}",
                                detail.card.title, s.season_name, v.version_key
                            ),
                            granularity: MediaMigrationGranularity::Version,
                            season_number: Some(s.season_number),
                            season_folder_id: s.folder_id.clone(),
                            season_folder_name: s.folder_name.clone(),
                            version_key: v.version_key.clone(),
                            file_ids: v.file_ids.clone(),
                            summary: format!(
                                "{} 单版本齐集（{}/{} 集）",
                                v.version_key, v.present_count, v.expected_count
                            ),
                        });
                    }
                }
            }
        }
    }
    out
}

pub async fn run_media_migration_rule(
    coord: &SyncCoordinator,
    rule_id: &str,
    dry_run: bool,
) -> Result<RuleEvalReport> {
    let mut rule = coord
        .db
        .get_media_migration_rule(rule_id)
        .await?
        .ok_or_else(|| anyhow!("自动归档规则不存在: {}", rule_id))?;
    let cfg = coord.db.load_config()?;
    let src_task = coord
        .db
        .get_task(&rule.src_task_id)
        .await?
        .ok_or_else(|| anyhow!("规则关联的源任务不存在: {}", rule.src_task_id))?;
    let src_drive = coord
        .db
        .get_drive(&src_task.drive_id)
        .await?
        .ok_or_else(|| anyhow!("源网盘不存在: {}", src_task.drive_id))?;

    let scanned = scan_task_media_entries(coord, &cfg, &src_drive, &src_task, None).await?;
    let overrides = coord
        .db
        .list_media_series_overrides()
        .await
        .unwrap_or_default();
    let now_ts = Utc::now().timestamp();

    let overrides_ref = &overrides;
    let cfg_ref = &cfg;
    let rule_ref = &rule;
    let per_entry_matches: Vec<Vec<RuleMatchCandidate>> = stream::iter(scanned)
        .map(|entry| async move {
            let ov = overrides_ref.get(&entry.series_key);
            let detail = enrich_scanned_entry(coord, cfg_ref, &entry, ov, true, false).await;
            evaluate_entry_against_rule(&detail, rule_ref, now_ts)
        })
        .buffer_unordered(RULE_EVAL_CONCURRENCY)
        .collect()
        .await;
    let mut candidates: Vec<RuleMatchCandidate> = per_entry_matches.into_iter().flatten().collect();
    candidates.sort_by(|a, b| a.item_key.cmp(&b.item_key));

    let mut report = RuleEvalReport {
        rule_id: rule.id.clone(),
        rule_name: rule.name.clone(),
        dry_run,
        matched_count: candidates.len(),
        executed_count: 0,
        approval_batch_id: None,
        candidates: candidates.clone(),
        errors: Vec::new(),
    };

    if dry_run || candidates.is_empty() {
        if !dry_run {
            rule.last_run_at = Some(Utc::now().to_rfc3339());
            rule.last_summary = "扫描完成，暂无符合归档条件的条目".to_string();
            let _ = coord.db.upsert_media_migration_rule(&rule).await;
        }
        return Ok(report);
    }

    match rule.execution_mode {
        MediaMigrationExecutionMode::Approval => {
            let batch_id = Uuid::new_v4().to_string();
            let items: Vec<PendingMediaMigrationItem> = candidates
                .iter()
                .map(|c| PendingMediaMigrationItem {
                    item_key: c.item_key.clone(),
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    src_task_id: rule.src_task_id.clone(),
                    dst_task_id: rule.dst_task_id.clone(),
                    dst_subpath: rule.dst_subpath.clone(),
                    folder_id: c.folder_id.clone(),
                    title: c.title.clone(),
                    granularity: c.granularity,
                    season_number: c.season_number,
                    season_folder_id: c.season_folder_id.clone(),
                    season_folder_name: c.season_folder_name.clone(),
                    version_key: c.version_key.clone(),
                    file_ids: c.file_ids.clone(),
                    merge_target_group: String::new(),
                    merge_source_groups: Vec::new(),
                    summary: c.summary.clone(),
                    conflict_policy: rule.conflict_policy.clone(),
                    shared_meta_mode: rule.shared_meta_mode,
                    refresh_emby: rule.refresh_emby,
                    refresh_rclone: rule.refresh_rclone,
                })
                .collect();
            let batch = PendingApprovalBatch {
                id: batch_id.clone(),
                kind: ApprovalBatchKind::MediaMigration,
                task_id: rule.src_task_id.clone(),
                task_name: format!("归档规则: {}", rule.name),
                created_at: Utc::now(),
                reason: format!(
                    "自动归档规则「{}」命中 {} 项可迁移媒体，待审核放行",
                    rule.name,
                    items.len()
                ),
                media_migration_items: items,
                ..Default::default()
            };
            coord.db.save_pending_approval(&batch).await?;
            report.approval_batch_id = Some(batch_id);
            rule.last_run_at = Some(Utc::now().to_rfc3339());
            rule.last_summary = format!("命中 {} 项，已生成待办审批", candidates.len());
            let _ = coord.db.upsert_media_migration_rule(&rule).await;
        }
        MediaMigrationExecutionMode::Auto => {
            let req = MediaCatalogMigrateReq {
                src_task_id: rule.src_task_id.clone(),
                dst_task_id: rule.dst_task_id.clone(),
                dst_subpath: rule.dst_subpath.clone(),
                conflict_policy: rule.conflict_policy.clone(),
                shared_meta_mode: rule.shared_meta_mode,
                refresh_emby: rule.refresh_emby,
                refresh_rclone: rule.refresh_rclone,
                items: candidates
                    .iter()
                    .map(|c| MediaCatalogMigrateItemReq {
                        folder_id: c.folder_id.clone(),
                        granularity: c.granularity,
                        season_number: c.season_number,
                        season_folder_id: c.season_folder_id.clone(),
                        season_folder_name: c.season_folder_name.clone(),
                        version_key: c.version_key.clone(),
                        file_ids: c.file_ids.clone(),
                        merge_target_group: String::new(),
                        merge_source_groups: Vec::new(),
                    })
                    .collect(),
            };
            let res = execute_catalog_migration(coord, &req).await?;
            report.executed_count = res.migrated_items;
            report.errors = res.errors;
            rule.last_run_at = Some(Utc::now().to_rfc3339());
            rule.last_summary = format!(
                "自动归档 {} / {} 项（搬移 {} 个元数据，重建 {} 个 STRM）",
                res.migrated_items,
                candidates.len(),
                res.moved_meta_files,
                res.regenerated_strms
            );
            let _ = coord.db.upsert_media_migration_rule(&rule).await;
        }
    }
    Ok(report)
}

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
    t0: std::time::Instant,
    job_guard: crate::engine::ActiveJobGuard,
) -> Result<crate::models::SyncExecutionStats> {
    let selected_set: Option<std::collections::HashSet<String>> = selected_keys
        .filter(|keys| !keys.is_empty())
        .map(|keys| keys.into_iter().collect());
    let chosen: Vec<_> = batch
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
    execute_media_migration_approval_batch_with_job(coord, batch, selected_keys, t0, job_guard)
        .await
}

pub async fn spawn_approve_media_migration_batch(
    coord: &SyncCoordinator,
    batch_id: &str,
    selected_keys: Option<Vec<String>>,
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
