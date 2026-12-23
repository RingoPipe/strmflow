use super::super::inspect::inspect_manual_emby_metadata_plan;
use super::super::types::{CloudMetaPullSummary, CloudMetaSyncPolicy};
use super::prepare::{
    build_pull_download_options, resolve_validated_local_mount, select_pending_downloads,
};
use super::summary::{apply_download_outcome, format_empty_pull_note};
use crate::api::integrations::emby_path::ResolvedManualEmbyPath;
use crate::engine::SyncCoordinator;
use crate::filemanager::{run_blocking_fs, BlockingFsTier};
use crate::metadata_transfer::{MetaReadPool, MetadataTransferPipeline};
use crate::models::{DriveRecord, SyncTask};
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;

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

    apply_download_outcome(&mut summary, outcome);
    Ok(summary)
}
