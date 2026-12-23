use super::super::emby_path::ResolvedManualEmbyPath;
use super::inspect::inspect_manual_emby_metadata_plan;
use super::types::{
    CloudMetaCandidate, CloudMetaCandidateKind, CloudMetaPullSummary, CloudMetaSyncPolicy,
};
use crate::engine::SyncCoordinator;
use crate::filemanager::{path_to_display_slash, run_blocking_fs, BlockingFsTier};
use crate::job_control::JobControl;
use crate::metadata_transfer::{
    MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetadataTransferPipeline,
};
use crate::models::{DriveRecord, MetaDownloadSource, SyncTask};
use crate::path_confinement::resolve_allowed_existing_path_with_roots_for_data_dir;
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

async fn resolve_validated_local_mount(
    coord: &SyncCoordinator,
    task: &SyncTask,
    mount_root_raw: &str,
    allowed_roots: Arc<Vec<PathBuf>>,
) -> Result<(bool, String)> {
    let raw = if mount_root_raw.trim().is_empty() {
        task.local_mount_root.trim().to_string()
    } else {
        mount_root_raw.trim().to_string()
    };
    if task.meta_download_source != MetaDownloadSource::LocalMount || raw.is_empty() {
        return Ok((false, String::new()));
    }
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let validated = run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "校验本地挂载元数据根目录",
        move || {
            let resolved = resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                &raw,
                &allowed_roots,
            )?;
            Ok(path_to_display_slash(&resolved))
        },
    )
    .await?;
    Ok((true, validated))
}

fn select_pending_downloads(
    candidates: Vec<CloudMetaCandidate>,
    policy: CloudMetaSyncPolicy,
    use_local_mount: bool,
    validated_mount: &str,
) -> Vec<MetaDownloadItem> {
    candidates
        .into_iter()
        .filter(|cand| {
            matches!(
                (policy, cand.kind),
                (
                    CloudMetaSyncPolicy::MissingOnly,
                    CloudMetaCandidateKind::MissingLocal
                ) | (
                    CloudMetaSyncPolicy::Overwrite,
                    CloudMetaCandidateKind::MissingLocal | CloudMetaCandidateKind::DiffLocal
                )
            )
        })
        .map(|cand| MetaDownloadItem {
            node: cand.node,
            full_cp: cand.full_cp,
            rel_path: cand.rel_path,
            dst: cand.dst,
            dst_display: cand.dst_display,
            is_overwrite: cand.kind == CloudMetaCandidateKind::DiffLocal,
            use_local_mount,
            local_mount_root: validated_mount.to_string(),
        })
        .collect()
}

fn build_pull_download_options(
    coord: &SyncCoordinator,
    drive_id: String,
    concurrency: usize,
    allowed_roots: Arc<Vec<PathBuf>>,
) -> MetaDownloadOptions {
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let coord_rl = coord.clone();
    MetaDownloadOptions {
        drive_id,
        concurrency,
        control: Some(Arc::new(JobControl::new())),
        stream_to_path: true,
        local_mount_resolver: Some(Arc::new(move |raw_src: &Path| {
            resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                &raw_src.to_string_lossy(),
                &allowed_roots,
            )
        })),
        on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
            coord_rl.emit_log(
                "WARN",
                "EmbyForceRefresh",
                format!(
                    "网盘元数据预拉取检测到连续 429 限流，自动降速：{} → {} 并发",
                    prev, next
                ),
            );
        })),
        on_progress: None,
    }
}

fn format_empty_pull_note(policy: CloudMetaSyncPolicy, summary: &CloudMetaPullSummary) -> String {
    let mode_label = match policy {
        CloudMetaSyncPolicy::MissingOnly => "仅拉取缺失",
        CloudMetaSyncPolicy::Overwrite => "拉取并覆盖",
        CloudMetaSyncPolicy::None => "不拉取",
    };
    if summary.skipped_oversized > 0 {
        format!(
            "网盘元数据预拉取（{}）：无需拉取（已一致 {} 个，超限跳过 {} 个）",
            mode_label, summary.skipped_identical, summary.skipped_oversized
        )
    } else {
        format!(
            "网盘元数据预拉取（{}）：无需拉取（已一致 {} 个）",
            mode_label, summary.skipped_identical
        )
    }
}

fn format_pull_completion_note(summary: &CloudMetaPullSummary) -> String {
    let mut stat_parts = vec![format!(
        "成功 {} 个（新增 {} / 覆盖 {}）",
        summary.downloaded, summary.added, summary.overwritten
    )];
    if summary.skipped_identical > 0 {
        stat_parts.push(format!("已一致跳过 {} 个", summary.skipped_identical));
    }
    if summary.skipped_oversized > 0 {
        stat_parts.push(format!("超限跳过 {} 个", summary.skipped_oversized));
    }
    if summary.failed > 0 {
        stat_parts.push(format!("失败 {} 个", summary.failed));
    }
    format!("网盘元数据预拉取完成：{}", stat_parts.join("，"))
}

pub(in crate::api::integrations) async fn pull_manual_emby_metadata(
    coord: &SyncCoordinator,
    resolved: &ResolvedManualEmbyPath,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
    policy: CloudMetaSyncPolicy,
) -> Result<CloudMetaPullSummary> {
    if policy == CloudMetaSyncPolicy::None {
        return Ok(CloudMetaPullSummary::default());
    }

    let plan = inspect_manual_emby_metadata_plan(coord, resolved, tasks, drives).await?;
    let mut summary = CloudMetaPullSummary {
        skipped_identical: plan.inspect.synced_identical_count,
        skipped_oversized: plan.inspect.oversized_count,
        ..Default::default()
    };

    let (Some(task), Some(drive), Some(local_dir)) = (plan.task, plan.drive, plan.local_dir) else {
        let reason = plan
            .inspect
            .reason
            .unwrap_or_else(|| "当前路径未关联可拉取的网盘同步任务".into());
        bail!("无法预拉取网盘元数据：{}", reason);
    };

    let allowed_roots = Arc::new(plan.allowed_roots);
    let (use_local_mount, validated_mount) =
        resolve_validated_local_mount(coord, &task, &plan.mount_root, Arc::clone(&allowed_roots))
            .await?;

    let pending_dls =
        select_pending_downloads(plan.candidates, policy, use_local_mount, &validated_mount);
    if pending_dls.is_empty() {
        summary
            .messages
            .push(format_empty_pull_note(policy, &summary));
        return Ok(summary);
    }

    let acc = coord
        .db
        .get_account(&drive.account_id)
        .await?
        .ok_or_else(|| anyhow!("未找到网盘 '{}' 绑定的账号", drive.drive_name))?;
    let (read_accts, read_pkey, read_strat, _pc, read_cd) =
        coord.resolve_drive_read_pool(&drive, &acc).await;
    let read_projects = crate::gdrive::count_distinct_projects(&read_accts);
    let concurrency = SyncCoordinator::resolve_meta_download_streams(
        task.num_threads,
        read_accts.len(),
        read_projects,
        task.meta_download_cap,
        use_local_mount,
        pending_dls.len(),
    );
    let read_pool = MetaReadPool {
        accounts: Arc::new(read_accts),
        pool_key: read_pkey,
        strategy: read_strat,
        cooldown_base_secs: read_cd,
    };

    let fs_guard = coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&local_dir), None)
        .await?;
    let mkdir_dir = local_dir.clone();
    run_blocking_fs(
        coord,
        BlockingFsTier::Interactive,
        "创建本地元数据目标目录",
        move || -> Result<()> {
            crate::path_utils::create_dir_all_inheriting_perms(&mkdir_dir)?;
            Ok(())
        },
    )
    .await?;

    let options = build_pull_download_options(
        coord,
        drive.drive_id.clone(),
        concurrency,
        Arc::clone(&allowed_roots),
    );
    let pipeline = MetadataTransferPipeline::new(coord.gdrive.clone(), coord.db.clone());
    let outcome = pipeline
        .download_batch(pending_dls, &read_pool, options)
        .await;
    // Release directory locks before any downstream Emby HTTP calls.
    drop(fs_guard);

    summary.downloaded = outcome.downloaded;
    for (_, item) in &outcome.succeeded_items {
        if item.is_overwrite {
            summary.overwritten += 1;
        } else {
            summary.added += 1;
        }
    }
    summary.failed = outcome.errors.len();
    for (rel, err) in outcome.errors {
        summary
            .errors
            .push(format!("网盘元数据拉取失败 {}: {}", rel, err));
    }
    summary.messages.push(format_pull_completion_note(&summary));

    Ok(summary)
}
