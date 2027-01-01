use super::super::grouping::enrich_scanned_entry;
use super::super::migrate::execute_catalog_migration;
use super::super::scanner::scan_task_media_entries;
use super::super::types::{
    MediaCatalogMigrateItemReq, MediaCatalogMigrateReq, RuleEvalReport, RuleMatchCandidate,
};
use super::evaluate::evaluate_entry_against_rule;
use crate::engine::SyncCoordinator;
use crate::models::{
    ApprovalBatchKind, MediaMigrationExecutionMode, MediaMigrationRule, PendingApprovalBatch,
    PendingMediaMigrationItem,
};
use anyhow::{anyhow, Result};
use chrono::Utc;
use futures::stream::{self, StreamExt};
use std::time::Instant;
use uuid::Uuid;

const RULE_EVAL_CONCURRENCY: usize = 6;

async fn enqueue_approval_batch(
    coord: &SyncCoordinator,
    rule: &mut MediaMigrationRule,
    candidates: &[RuleMatchCandidate],
    report: &mut RuleEvalReport,
) -> Result<()> {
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
            merge_target_group: c.merge_target_group.clone(),
            merge_source_groups: c.merge_source_groups.clone(),
            has_connector_cluster: c.has_connector_cluster,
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
    let _ = coord.db.upsert_media_migration_rule(rule).await;
    Ok(())
}

async fn execute_auto_rule_migration(
    coord: &SyncCoordinator,
    rule: &mut MediaMigrationRule,
    candidates: &[RuleMatchCandidate],
    report: &mut RuleEvalReport,
) -> Result<()> {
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
                merge_target_group: c.merge_target_group.clone(),
                merge_source_groups: c.merge_source_groups.clone(),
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
    let _ = coord.db.upsert_media_migration_rule(rule).await;
    Ok(())
}

pub async fn run_media_migration_rule(
    coord: &SyncCoordinator,
    rule_id: &str,
    dry_run: bool,
) -> Result<RuleEvalReport> {
    let started = Instant::now();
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
    let scanned_count = scanned.len();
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
            if coord.is_shutting_down() {
                return Vec::new();
            }
            let ov = overrides_ref.get(&entry.series_key);
            let detail = enrich_scanned_entry(coord, cfg_ref, &entry, ov, true, false).await;
            evaluate_entry_against_rule(&detail, rule_ref, now_ts)
        })
        .buffer_unordered(RULE_EVAL_CONCURRENCY)
        .collect()
        .await;
    if coord.is_shutting_down() {
        anyhow::bail!("服务正在关闭，已中止归档规则评估");
    }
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
        tracing::info!(
            rule = %rule.name,
            dry_run = dry_run,
            scanned = scanned_count,
            matched = report.matched_count,
            latency_ms = started.elapsed().as_millis() as u64,
            "自动归档规则评估完成"
        );
        return Ok(report);
    }

    match rule.execution_mode {
        MediaMigrationExecutionMode::Approval => {
            enqueue_approval_batch(coord, &mut rule, &candidates, &mut report).await?;
        }
        MediaMigrationExecutionMode::Auto => {
            let (approval_items, auto_items): (Vec<_>, Vec<_>) =
                candidates.into_iter().partition(|c| c.requires_approval);
            let mut summary_parts: Vec<String> = Vec::new();
            if !auto_items.is_empty() {
                execute_auto_rule_migration(coord, &mut rule, &auto_items, &mut report).await?;
                summary_parts.push(rule.last_summary.clone());
            }
            if !approval_items.is_empty() {
                enqueue_approval_batch(coord, &mut rule, &approval_items, &mut report).await?;
                summary_parts.push(format!(
                    "{} 项命中同源连接词拆分已转入待办审批",
                    approval_items.len()
                ));
            }
            if summary_parts.len() > 1 {
                rule.last_summary = summary_parts.join("；");
                let _ = coord.db.upsert_media_migration_rule(&rule).await;
            }
        }
    }
    tracing::info!(
        rule = %rule.name,
        dry_run = dry_run,
        scanned = scanned_count,
        matched = report.matched_count,
        executed = report.executed_count,
        approval_batch = ?report.approval_batch_id,
        errors = report.errors.len(),
        latency_ms = started.elapsed().as_millis() as u64,
        "自动归档规则执行完成"
    );
    Ok(report)
}
