use super::super::super::incremental::PendingTaskDownstream;
use super::super::super::SyncCoordinator;
use super::super::state::TaskApplyPlan;
use crate::models::{AppConfig, DownstreamChangeEvent, DriveRecord, SyncExecutionStats, SyncTask};
use anyhow::{anyhow, Result};

pub(super) async fn append_created_or_moved_dir_events(plan: &mut TaskApplyPlan) -> Result<()> {
    let created_or_moved_dirs = std::mem::take(&mut plan.created_or_moved_dirs);
    if created_or_moved_dirs.is_empty() {
        return Ok(());
    }
    let existing_dirs = tokio::task::spawn_blocking(move || {
        created_or_moved_dirs
            .into_iter()
            .filter(|(local_dir, _)| local_dir.exists())
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| anyhow!("检查目录状态任务异常: {}", e))?;
    for (local_dir, cloud_dir) in existing_dirs {
        plan.downstream_events.push(DownstreamChangeEvent {
            action: "create".into(),
            media_kind: "folder".into(),
            is_dir: true,
            cloud_rel_path: cloud_dir,
            local_path: local_dir.to_string_lossy().to_string(),
            file_size: 0,
        });
    }
    Ok(())
}

pub(super) async fn build_task_apply_downstream(
    coord: &SyncCoordinator,
    task: &SyncTask,
    drive: &DriveRecord,
    cfg: &AppConfig,
    dry_run: bool,
    stats: &SyncExecutionStats,
    plan: TaskApplyPlan,
) -> Option<PendingTaskDownstream> {
    if dry_run || (plan.downstream_events.is_empty() && plan.extra_broadcasts.is_empty()) {
        return None;
    }
    if !plan.downstream_events.is_empty() {
        coord
            .record_downstream_media_activities(
                task,
                &plan.downstream_events,
                stats.meta_deleted_or_gc,
            )
            .await;
    }
    Some(PendingTaskDownstream {
        cfg: cfg.clone(),
        task_name: task.name.clone(),
        drive_id: drive.drive_id.clone(),
        protected_roots: plan.protected_roots,
        downstream_events: plan.downstream_events,
        broadcast_event: "realtime_strm".into(),
        broadcast_title: "StrmFlow 实时同步播报".into(),
        stats: stats.clone(),
        extra_broadcasts: plan.extra_broadcasts,
    })
}
